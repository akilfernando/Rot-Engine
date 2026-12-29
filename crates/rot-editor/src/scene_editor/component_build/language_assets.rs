//! The pictures and sounds other languages use instead of the ones a scene
//! carries. Every language's are packed, in a folder of their own, so the
//! size report can say how much they add. An entry for an asset the scene
//! does not carry packs nothing.
use super::super::localized_assets::{asset_name, kind, replacement_reason, Kind};
use super::*;
use rot_assets::TextureRole;
use rot_scene::localization::assets::LanguageAssets;

#[derive(Clone, Debug, Default)]
pub(super) struct Packed {
    pub(super) textures: BTreeMap<String, TextureRole>,
    pub(super) sounds: BTreeSet<String>,
    /// Entries the game will pass over.
    pub(super) warnings: Vec<String>,
}

impl Packed {
    pub(super) fn collect(
        table: &LanguageAssets,
        textures: &BTreeMap<String, TextureRole>,
        sounds: &BTreeSet<String>,
        store: Option<&AssetStore>,
    ) -> Self {
        let mut packed = Self::default();
        for (asset, cells) in &table.rows {
            if !textures.contains_key(asset) && !sounds.contains(asset) {
                continue;
            }
            let Some(original) = store.and_then(|store| kind(store, asset)) else {
                continue; // the build itself reports a missing original
            };
            for (language, id) in table.languages.iter().zip(cells) {
                if id.is_empty() || id == asset {
                    continue;
                }
                if let Some(reason) = replacement_reason(store, original, id) {
                    packed.warnings.push(format!(
                        "{} ({language}): {}: {}",
                        asset_name(store, asset),
                        asset_name(store, id),
                        reason.text()
                    ));
                    continue;
                }
                if textures.contains_key(id) || sounds.contains(id) {
                    continue; // packed with the scene's own
                }
                match original {
                    Kind::Texture(role) => {
                        packed.textures.insert(id.clone(), role);
                    }
                    Kind::Sound => {
                        packed.sounds.insert(id.clone());
                    }
                }
            }
        }
        packed
    }

    pub(super) fn ids(&self) -> impl Iterator<Item = &String> {
        self.textures.keys().chain(&self.sounds)
    }
}
