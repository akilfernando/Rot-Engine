//! A texture's own Max Size, Compression, Filter and Edges in the asset
//! Inspector, with the format and GPU size a build gives it.
//! Edits travel through the asset worker and join scene Undo like sound
//! import settings do.
use super::ComponentWorkspace;
use crate::strings::Text;
use eframe::egui;
use rot_assets::{
    texture_build_cost, AssetInfo, AssetKind, AssetStatus, AssetStore, TextureBuildCost,
    TextureCompression, TextureEdgeMode, TextureFilterMode, TextureFormat, TextureImportSettings,
    Uncompressed, MAX_TEXTURE_EDGE, TEXTURE_MAX_SIZES,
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

pub(super) fn filter_label(filter: TextureFilterMode) -> &'static str {
    match filter {
        TextureFilterMode::Smooth => Text::TextureFilterSmooth.plain(),
        TextureFilterMode::Pixel => Text::TextureFilterPixel.plain(),
    }
}

pub(super) fn edges_label(edges: TextureEdgeMode) -> &'static str {
    match edges {
        TextureEdgeMode::Repeat => Text::TextureEdgesRepeat.plain(),
        TextureEdgeMode::Clamp => Text::TextureEdgesClamp.plain(),
    }
}

pub(super) fn compression_label(compression: TextureCompression) -> &'static str {
    match compression {
        TextureCompression::Automatic => Text::TextureCompressionAutomatic.plain(),
        TextureCompression::None => Text::TextureCompressionNone.plain(),
    }
}

pub(super) fn build_format_label(cost: &TextureBuildCost) -> &'static str {
    match cost.format {
        Ok(TextureFormat::Bc1Srgb) => Text::TextureFormatBc1,
        Ok(TextureFormat::Bc3Srgb) => Text::TextureFormatBc3,
        Ok(TextureFormat::Bc4Unorm) => Text::TextureFormatBc4,
        Ok(TextureFormat::Bc5Unorm) => Text::TextureFormatBc5,
        Ok(_) | Err(Uncompressed::Chosen) => Text::TextureUncompressed,
        Err(Uncompressed::Data) => Text::TextureUncompressedData,
        Err(Uncompressed::Hdr) => Text::TextureUncompressedHdr,
        Err(Uncompressed::NormalNotUnitLength) => Text::TextureUncompressedNormal,
    }
    .plain()
}

/// The Build Size line: the GPU size and, when blocks shrink it, the
/// uncompressed size beside it.
pub(super) fn build_size_label(cost: &TextureBuildCost) -> String {
    let size = |bytes: usize| crate::build_size::size(bytes as u64);
    if cost.gpu_bytes == cost.uncompressed_bytes || !cost.block_aligned {
        size(cost.uncompressed_bytes)
    } else {
        Text::TextureBuildSizeCompared
            .plain()
            .replace("{size}", &size(cost.gpu_bytes))
            .replace("{full}", &size(cost.uncompressed_bytes))
    }
}

/// The last texture whose build cost the Inspector showed. Scanning a large
/// Base Color or normal map is not free, so it runs once per texture and
/// settings, not every frame.
pub(in crate::scene_editor) struct CostCache {
    id: String,
    texture: usize,
    settings: TextureImportSettings,
    cost: TextureBuildCost,
}

fn cached_cost(
    cache: &mut Option<CostCache>,
    id: &str,
    texture: &rot_assets::Texture,
    settings: TextureImportSettings,
) -> TextureBuildCost {
    let address = std::ptr::from_ref(texture) as usize;
    match cache {
        Some(hit) if hit.id == id && hit.texture == address && hit.settings == settings => hit.cost,
        _ => {
            let cost = texture_build_cost(texture, &settings);
            *cache = Some(CostCache {
                id: id.to_owned(),
                texture: address,
                settings,
                cost,
            });
            cost
        }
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

/// Every Max Size with its label.
#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
pub(super) fn size_choices() -> impl Iterator<Item = (u32, &'static str)> {
    TEXTURE_MAX_SIZES.into_iter().zip(SIZE_LABELS)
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
        let cost = cached_cost(&mut self.asset_browser.texture_cost, id, texture, before);
        let id = id.to_owned();
        ui.separator();
        ui.label(format!(
            "{} · {} × {}",
            Text::TextureImportedSize.plain(),
            texture.width,
            texture.height
        ));
        ui.label(format!(
            "{} · {}",
            Text::TextureBuildFormat.plain(),
            build_format_label(&cost)
        ))
        .on_hover_text(Text::TextureBuildFormatHelp.plain());
        ui.label(format!(
            "{} · {}",
            Text::TextureBuildSize.plain(),
            build_size_label(&cost)
        ))
        .on_hover_text(if cost.format.is_ok() && !cost.block_aligned {
            Text::TextureBuildSizeExpanded.plain()
        } else {
            Text::TextureBuildSizeHelp.plain()
        });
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
                            size_choices(),
                        );
                        selected.max_size = Some(chosen);
                        selected.compression = super::component_sound_audition::import_choice(
                            ui,
                            "texture-compression",
                            Text::TextureCompression,
                            before.compression,
                            compression_label(before.compression),
                            [TextureCompression::Automatic, TextureCompression::None]
                                .map(|choice| (choice, compression_label(choice))),
                        );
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
            compression: TextureCompression::None,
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

    /// The Compression row's edit path, its Undo and Redo, the Build Format
    /// and Build Size lines, and the same setting through MCP.
    #[cfg(target_os = "linux")]
    #[test]
    fn compression_row_edits_with_undo_and_mcp_sets_and_reads_it() {
        use rot_scene::component_scene::{ComponentScene, ComponentSession};
        use serde_json::{json, Value};
        use std::time::{Duration, Instant};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let path = root.join("scene.json");
        ComponentScene::from_legacy(
            &rot_scene::Session::new(rot_scene::Scene::empty("compression")).unwrap(),
        )
        .unwrap()
        .save_new(&path)
        .unwrap();
        std::fs::create_dir(root.join("Assets")).unwrap();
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
        std::fs::write(root.join("Assets/tiles.png"), png).unwrap();
        let sidecar = root.join("Assets/tiles.png.rotmeta");
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let ctx = egui::Context::default();
        let wait = |editor: &mut ComponentWorkspace,
                    mut done: Box<dyn FnMut(&ComponentWorkspace) -> bool>| {
            let limit = Instant::now() + Duration::from_secs(10);
            while !done(editor) {
                assert!(Instant::now() < limit, "waiting for texture settings");
                editor.poll_asset_write(&ctx, false);
                editor.poll_assets(&ctx);
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        wait(&mut editor, Box::new(|editor| !editor.assets_loading()));
        let original = std::fs::read(&sidecar).unwrap();
        let id = editor.assets.as_ref().unwrap().inspect()[0].id.clone();
        let has = |compression| {
            let id = id.clone();
            Box::new(move |editor: &ComponentWorkspace| {
                !editor.sound_settings_busy()
                    && editor
                        .assets
                        .as_ref()
                        .unwrap()
                        .asset_info(&id)
                        .unwrap()
                        .texture_settings
                        .compression
                        == compression
            })
        };
        // What the Inspector shows, through the same cache it draws from.
        let lines = |editor: &mut ComponentWorkspace| {
            let store = editor.assets.as_ref().unwrap();
            let settings = store.asset_info(&id).unwrap().texture_settings;
            let texture = store.texture(&id).unwrap();
            let cost = cached_cost(
                &mut editor.asset_browser.texture_cost,
                &id,
                texture,
                settings,
            );
            (build_format_label(&cost), build_size_label(&cost))
        };
        // 64 × 64 RGBA8 with mips is 21,844 bytes; BC1 is 2,744.
        assert_eq!(
            lines(&mut editor),
            ("BC1", "2.7 KB (21.8 KB uncompressed)".to_owned())
        );

        let none = TextureImportSettings {
            compression: TextureCompression::None,
            ..Default::default()
        };
        editor.queue_texture_settings(id.clone(), none);
        wait(&mut editor, has(TextureCompression::None));
        assert!(std::fs::read_to_string(&sidecar)
            .unwrap()
            .contains("\"texture_compression\": \"none\""));
        assert_eq!(lines(&mut editor), ("Uncompressed", "21.8 KB".to_owned()));
        let revision = editor.session.revision();
        assert_eq!(revision, 1);
        editor.prefab_history(revision, true).unwrap();
        wait(&mut editor, has(TextureCompression::Automatic));
        assert_eq!(std::fs::read(&sidecar).unwrap(), original);
        assert_eq!(lines(&mut editor).0, "BC1");
        editor
            .prefab_history(editor.session.revision(), false)
            .unwrap();
        wait(&mut editor, has(TextureCompression::None));
        assert_eq!(lines(&mut editor).0, "Uncompressed");

        // MCP: refuse a named format, set Automatic, read the build cost.
        let call = |editor: &mut ComponentWorkspace, compression: &str| -> Value {
            let args = json!({
                "expected_session_token": "test-token",
                "expected_revision": editor.session.revision().to_string(),
                "expected_asset_revision": editor.assets.as_ref().unwrap().revision().to_string(),
                "asset_id": id,
                "compression": compression,
            });
            let (lease, mut reply, _authority) =
                crate::bridge::owned_test_lease(Instant::now() + Duration::from_secs(10));
            editor.dispatch_asset_write("test-token", "asset_texture_settings", &args, lease);
            let limit = Instant::now() + Duration::from_secs(10);
            loop {
                editor.poll_asset_write(&ctx, false);
                editor.poll_assets(&ctx);
                if let Some(result) = reply() {
                    return result;
                }
                assert!(Instant::now() < limit, "waiting for asset_texture_settings");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let refused = call(&mut editor, "bc7");
        assert_eq!(refused["error"]["code"], "invalid_arguments", "{refused}");
        assert!(std::fs::read_to_string(&sidecar)
            .unwrap()
            .contains("\"texture_compression\": \"none\""));
        let row = |editor: &mut ComponentWorkspace| {
            let page = editor.ai_command("test-token", "asset_inspect", &json!({}));
            page["result"]["assets"]
                .as_array()
                .unwrap()
                .iter()
                .find(|asset| asset["id"] == id.as_str())
                .unwrap()
                .clone()
        };
        let before = row(&mut editor);
        assert_eq!(before["build_format"], "uncompressed", "{before}");
        assert_eq!(before["build_gpu_bytes"], 21_844);
        assert_eq!(before["texture_settings"]["compression"], "none");
        let set = call(&mut editor, "automatic");
        assert_eq!(set["ok"], true, "{set}");
        wait(&mut editor, has(TextureCompression::Automatic));
        let after = row(&mut editor);
        assert_eq!(after["build_format"], "bc1", "{after}");
        assert_eq!(after["build_gpu_bytes"], 2_744);
        assert!(after.get("texture_settings").is_none(), "{after}");
        assert_eq!(std::fs::read(&sidecar).unwrap(), original);
    }

    #[test]
    fn size_labels_match_the_choices() {
        for (size, label) in TEXTURE_MAX_SIZES.iter().zip(SIZE_LABELS) {
            assert_eq!(size.to_string(), label);
        }
    }
}
