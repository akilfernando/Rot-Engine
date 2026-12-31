//! The pictures and sounds other languages use instead of the ones a scene
//! carries. Every language's are packed, in a folder of their own, so the
//! size report can say how much they add. An entry for an asset the scene
//! does not carry packs nothing.
use super::super::localized_assets::{usable, Kind};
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
        for asset in table.rows.keys() {
            if !textures.contains_key(asset) && !sounds.contains(asset) {
                continue;
            }
            // The build itself reports a missing original.
            let found = store.and_then(|store| usable(table, asset, store));
            let Some((original, ids, warnings)) = found else {
                continue;
            };
            packed.warnings.extend(warnings);
            for id in ids {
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
