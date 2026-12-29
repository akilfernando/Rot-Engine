//! Sprite Atlas pages in a build. A page takes the place of the pictures
//! that only sprites and tilemaps draw; one that something else reads too is
//! packaged as itself as well.
use super::super::component_workspace::sprite_atlas_files::{Inputs, Packing};
use super::*;
use rot_assets::atlas::Page;
use rot_scene::component_scene::ComponentScene;

#[derive(Default)]
pub(super) struct Atlases {
    packings: Vec<Packing>,
    /// Every picture on a page.
    held: BTreeSet<String>,
    /// Pictures this scene draws from a page alone.
    alone: BTreeSet<String>,
}

impl Atlases {
    /// The atlases that hold a picture this scene draws, with all of their
    /// pictures, so that scenes which share an atlas have the same pages.
    pub(super) fn collect(
        store: Option<&AssetStore>,
        scene: &ComponentScene,
        needs: &DrawDependencies,
    ) -> Self {
        let Some(store) = store.filter(|_| !needs.sprite_textures.is_empty()) else {
            return Self::default();
        };
        let mut packings = Inputs::for_build(store, scene).packings();
        packings.retain(|packing| packing.ids().any(|id| needs.sprite_textures.contains(id)));
        let held: BTreeSet<_> = packings.iter().flat_map(Packing::ids).cloned().collect();
        // A script could put a picture it finds on a component of its own
        // making, which reads the texture itself.
        let alone = if adds_components(scene) {
            BTreeSet::new()
        } else {
            (needs.sprite_textures.iter())
                .filter(|id| held.contains(*id) && !needs.shared_textures.contains(*id))
                .cloned()
                .collect()
        };
        Self {
            packings,
            held,
            alone,
        }
    }

    pub(super) fn ids(&self) -> impl Iterator<Item = &String> {
        self.held.iter()
    }

    pub(super) fn holds(&self, id: &str) -> bool {
        self.held.contains(id)
    }

    /// Whether the package leaves the picture itself out.
    pub(super) fn stands_in_for(&self, id: &str) -> bool {
        self.alone.contains(id)
    }

    pub(super) fn pack(&self) -> Result<Vec<Page>, rot_assets::AssetError> {
        let packed = self.packings.iter().map(Packing::pack);
        Ok(packed.collect::<Result<Vec<_>, _>>()?.concat())
    }
}

/// Whether a script of the scene, or of a prefab it can spawn, may add a
/// component.
fn adds_components(scene: &ComponentScene) -> bool {
    let calls = |text: &str| text.contains("add_component");
    std::iter::once(scene)
        .chain(scene.runtime_prefabs.values().map(|prefab| prefab.scene()))
        .any(|scene| {
            (scene.sources.values()).any(|source| calls(&source.text))
                || (scene.script_files.values()).any(|file| calls(&file.text))
                || (scene.script_modules.values()).any(|module| calls(&module.text))
        })
}
