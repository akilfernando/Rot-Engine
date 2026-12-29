//! The one place where a picture the game names becomes the one the shown
//! language draws. The map a renderer and the Game UI read has the
//! replacement's pixels under the original's ID, so scenes, saves and
//! messages keep naming the original. Both notice a change by the texture
//! itself, not by its ID.
use crate::TextureMap;
use rot_scene::localization::assets::AssetChoices;
use std::sync::Arc;

/// `loaded` as `choices` draws it: each replaced texture that is loaded has
/// the first of its choices that is loaded in the same texture role. `None`
/// when nothing changes, so `loaded` is drawn as it is.
pub fn shown(loaded: &TextureMap, choices: &AssetChoices) -> Option<TextureMap> {
    let mut map = None;
    for (id, _) in choices.iter() {
        let Some(original) = loaded.get(id) else {
            continue;
        };
        let shown = choices.pick(id, |other| {
            loaded
                .get(other)
                .is_some_and(|texture| texture.role == original.role)
        });
        if shown != id {
            // Picked from `loaded`, so a replaced replacement is not
            // followed again.
            let texture = Arc::clone(&loaded[shown]);
            map.get_or_insert_with(|| loaded.clone())
                .insert(id.to_owned(), texture);
        }
    }
    map
}

/// The last map [`shown`] made, for a host that draws many frames in one
/// language. Start a new one when the loaded textures change.
#[derive(Clone, Debug, Default)]
pub struct ShownTextures {
    language: Option<Arc<AssetChoices>>,
    map: Option<TextureMap>,
}

impl ShownTextures {
    fn has(&self, language: &Arc<AssetChoices>) -> bool {
        self.language
            .as_ref()
            .is_some_and(|last| Arc::ptr_eq(last, language))
    }

    /// Get ready to draw frames in `language`. Cheap when it is the last
    /// one's, and for a frame with none, which draws `loaded` as it is.
    pub fn follow(&mut self, loaded: &TextureMap, language: Option<&Arc<AssetChoices>>) {
        if let Some(language) = language.filter(|language| !self.has(language)) {
            self.map = shown(loaded, language);
            self.language = Some(Arc::clone(language));
        }
    }

    /// What to draw a frame in `language` with, after [`Self::follow`].
    pub fn textures<'a>(
        &'a self,
        loaded: &'a TextureMap,
        language: Option<&Arc<AssetChoices>>,
    ) -> &'a TextureMap {
        language
            .filter(|language| self.has(language))
            .and(self.map.as_ref())
            .unwrap_or(loaded)
    }

    /// [`Self::follow`] and [`Self::textures`] in one.
    pub fn for_frame<'a>(
        &'a mut self,
        loaded: &'a TextureMap,
        frame: &rot_scene::SceneDrawFrame,
    ) -> &'a TextureMap {
        self.follow(loaded, frame.language_assets());
        self.textures(loaded, frame.language_assets())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rot_assets::{Texture, TextureRole};
    use rot_scene::localization::assets::LanguageAssets;

    fn texture(width: u32, role: TextureRole) -> Arc<Texture> {
        Arc::new(Texture {
            role,
            format: rot_assets::TextureFormat::Rgba8Srgb,
            width,
            height: 1,
            mips: Vec::new(),
            sampling: Default::default(),
        })
    }

    fn choices(text: &str, language: &str) -> Arc<AssetChoices> {
        let table = LanguageAssets::parse_bytes(text.as_bytes()).unwrap();
        Arc::new(table.choices(language, Some("en")))
    }

    fn loaded() -> TextureMap {
        [
            ("sign", texture(1, TextureRole::BaseColor)),
            ("sign-en", texture(2, TextureRole::BaseColor)),
            ("sign-fr", texture(3, TextureRole::BaseColor)),
            ("normal", texture(4, TextureRole::Data)),
        ]
        .map(|(id, texture)| (id.to_owned(), texture))
        .into()
    }

    #[test]
    fn the_original_id_draws_the_replacement() {
        let loaded = loaded();
        let table = "asset,en,fr,de\nsign,sign-en,sign-fr,\nsign-en,,sign,\n";
        for (language, width) in [("fr", 3), ("de", 2), ("en", 2)] {
            let map = shown(&loaded, &choices(table, language)).unwrap();
            assert_eq!(map["sign"].width, width, "{language}");
            assert_eq!(map.len(), loaded.len());
        }
        // `sign-en` draws `sign` in French, and `sign` is not followed on.
        assert_eq!(
            shown(&loaded, &choices(table, "fr")).unwrap()["sign-en"].width,
            1
        );
    }

    #[test]
    fn a_missing_or_different_kind_of_picture_is_passed_over() {
        let loaded = loaded();
        for (table, width) in [
            ("asset,en,fr\nsign,sign-en,gone\n", Some(2)),
            ("asset,en,fr\nsign,sign-en,normal\n", Some(2)),
            ("asset,fr\nsign,normal\n", None),
            ("asset,fr\nsign,gone\n", None),
            ("asset,fr\ngone,sign\n", None),
        ] {
            let map = shown(&loaded, &choices(table, "fr"));
            assert_eq!(map.map(|map| map["sign"].width), width, "{table}");
        }
    }

    #[test]
    fn one_map_serves_every_frame_of_a_language() {
        let loaded = loaded();
        let fr = choices("asset,fr\nsign,sign-fr\n", "fr");
        let mut seen = ShownTextures::default();
        assert!(std::ptr::eq(seen.textures(&loaded, Some(&fr)), &loaded));
        seen.follow(&loaded, Some(&fr));
        assert_eq!(seen.textures(&loaded, Some(&fr))["sign"].width, 3);
        let first = std::ptr::from_ref(seen.textures(&loaded, Some(&fr)));
        // A view with no language between two frames keeps the map.
        seen.follow(&loaded, None);
        assert!(std::ptr::eq(seen.textures(&loaded, None), &loaded));
        seen.follow(&loaded, Some(&fr));
        assert!(std::ptr::eq(first, seen.textures(&loaded, Some(&fr))));
    }
}
