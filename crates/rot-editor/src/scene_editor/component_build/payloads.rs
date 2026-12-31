//! How a build lists the files it writes, so that the player reads each as
//! the editor does.
use rot_app::creation::CreationManifest;
use rot_assets::{AssetError, AssetKind, ExportPayload, ExportSnapshot, TextureRole};
use std::collections::{BTreeMap, BTreeSet};

/// The files a manifest is to list, by what the game reads them as.
pub(super) struct Listed<'a> {
    pub(super) meshes: &'a BTreeSet<String>,
    pub(super) roles: &'a BTreeMap<String, TextureRole>,
    pub(super) sounds: &'a BTreeSet<String>,
}

impl Listed<'_> {
    /// Add the file `id` to `manifest` with all the player needs to read
    /// `payload`. `path` says where a file with an extension goes. Gives the
    /// path and the extension.
    pub(super) fn add(
        &self,
        manifest: &mut CreationManifest,
        assets: &ExportSnapshot,
        id: &str,
        payload: &ExportPayload,
        path: impl FnOnce(&str) -> String,
    ) -> Result<(String, String), AssetError> {
        let (extension, map) = if self.meshes.contains(id) {
            let policy = assets
                .mesh_normal_policy(id)
                .ok_or_else(|| AssetError(format!("Mesh {id} needs a valid import.")))?;
            manifest.mesh_normal_policies.insert(id.into(), policy);
            (rot_assets::PACKAGED_MESH_EXTENSION, &mut manifest.meshes)
        } else if let Some(role) = self.roles.get(id) {
            if assets.texture_role(id) != Some(*role) {
                return Err(AssetError(format!(
                    "Texture {id} has the wrong import role."
                )));
            }
            if let Some(settings) = assets
                .texture_settings(id)
                .map(rot_assets::TextureImportSettings::for_player)
                .filter(|settings| !settings.is_default())
            {
                manifest.texture_settings.insert(id.into(), settings);
            }
            let extension = if payload.is_cooked_texture() {
                rot_assets::cooked_texture::EXTENSION
            } else {
                assets.texture_package_extension(id).ok_or_else(|| {
                    AssetError(format!("Texture {id} needs a supported extension."))
                })?
            };
            (extension, &mut manifest.textures)
        } else if self.sounds.contains(id) && assets.kind(id) == Some(AssetKind::Sound) {
            if let Some(beat) = assets.sound_beat(id) {
                manifest.sound_beats.insert(id.into(), beat);
            }
            (
                if matches!(payload, ExportPayload::CookedSound { .. }) {
                    rot_assets::audio_cook::EXTENSION
                } else {
                    assets.sound_package_extension(id).ok_or_else(|| {
                        AssetError(format!("Sound {id} needs a supported extension."))
                    })?
                },
                manifest.sounds.as_mut().expect("sound map"),
            )
        } else {
            return Err(AssetError(format!("Resource {id} has the wrong type.")));
        };
        let path = path(extension);
        map.insert(id.into(), path.clone());
        match payload {
            ExportPayload::Bytes(_) => {}
            ExportPayload::CookedSound { pin, streaming, .. } => {
                if *streaming {
                    manifest.streamed_sounds.insert(id.into());
                }
                manifest.cooked_sounds.insert(id.into(), *pin);
            }
            ExportPayload::StreamedSound { .. } => {
                manifest.streamed_sounds.insert(id.into());
            }
        }
        Ok((path, extension.to_owned()))
    }
}
