//! The textures of a build that only its World Parts use. They are read when
//! a part comes near, and let go when no part in the game uses them.
use super::{Component, ComponentScene, CreationManifest, DrawDependencies};
use crate::{ResourceRoot, TextureMap};
use rot_assets::Texture;
use rot_behavior::part_assets::{PartAssets, PartContent};
use rot_scene::component_scene::scene_part_key;
use rot_scene::PropertyValue;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError, Weak};

/// Reads the textures of World Parts from a build.
pub struct PartTextures {
    root: ResourceRoot,
    manifest: CreationManifest,
    /// By scene file, the textures that nothing but World Parts uses.
    own: BTreeMap<String, BTreeSet<String>>,
    /// Those in memory now, so that parts share them.
    read: Mutex<BTreeMap<String, Weak<Texture>>>,
}

impl std::fmt::Debug for PartTextures {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("PartTextures").field(&self.own).finish()
    }
}

/// The scene files that only World Parts bring: no script may load them.
fn part_files(scene: &ComponentScene) -> BTreeSet<String> {
    let documents =
        std::iter::once(scene).chain(scene.runtime_prefabs.values().map(|prefab| prefab.scene()));
    let (mut parts, mut loaded) = (BTreeSet::new(), BTreeSet::new());
    for component in documents
        .flat_map(|scene| &scene.objects)
        .flat_map(|object| &object.components)
    {
        match &component.kind {
            Component::WorldPart(part) => parts.extend(part.scene.clone()),
            Component::Script { binding, .. } => {
                for value in binding.properties.values() {
                    match value {
                        PropertyValue::SceneRef(file) => loaded.extend(file.clone()),
                        PropertyValue::SceneList(files) => {
                            loaded.extend(files.iter().flatten().cloned());
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    parts.retain(|file| !loaded.contains(file));
    parts
}

impl CreationManifest {
    /// The textures `scene` needs at all times, and what reads the others
    /// when their World Part comes near; `None` when there are none.
    pub fn load_textures_for(
        &self,
        root: &ResourceRoot,
        scene: &ComponentScene,
    ) -> Result<(TextureMap, Option<Arc<PartTextures>>), String> {
        let files = part_files(scene);
        if files.is_empty() {
            return Ok((self.load_textures(root)?, None));
        }
        let mut rest = scene.clone();
        for file in &files {
            rest.runtime_prefabs.remove(&scene_part_key(file));
        }
        let kept = DrawDependencies::from_components(&rest)?.texture_roles;
        // A picture of an atlas page is laid out with the page.
        let packed = |id: &str| {
            let mut pages = self.atlas_pages.values();
            pages.any(|page| page.sprites.contains_key(id))
        };
        let mut own = BTreeMap::new();
        for file in files {
            let Some(part) = scene.runtime_prefabs.get(&scene_part_key(&file)) else {
                continue;
            };
            let uses = DrawDependencies::from_components(part.scene())?.texture_roles;
            let uses = uses.into_keys().filter(|id| {
                self.textures.contains_key(id)
                    && !self.language_assets.contains(id)
                    && !kept.contains_key(id)
                    && !packed(id)
            });
            own.insert(file, uses.collect::<BTreeSet<_>>());
        }
        self.validate()?;
        let textures =
            self.load_texture_files(root, |id| !own.values().any(|uses| uses.contains(id)))?;
        if own.values().all(BTreeSet::is_empty) {
            return Ok((textures, None));
        }
        let parts = PartTextures {
            root: root.clone(),
            manifest: self.clone(),
            own,
            read: Mutex::default(),
        };
        Ok((textures, Some(Arc::new(parts))))
    }
}

impl PartTextures {
    /// Every texture that comes and goes with a part.
    pub fn ids(&self) -> BTreeSet<String> {
        self.own.values().flatten().cloned().collect()
    }

    fn read(&self, id: &str) -> Result<Arc<Texture>, String> {
        let held = || self.read.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(texture) = held().get(id).and_then(Weak::upgrade) {
            return Ok(texture);
        }
        let texture = self.manifest.load_texture(&self.root, id)?;
        // Another part may have read it meanwhile: both use the first one.
        let mut held = held();
        if let Some(first) = held.get(id).and_then(Weak::upgrade) {
            return Ok(first);
        }
        held.insert(id.to_owned(), Arc::downgrade(&texture));
        Ok(texture)
    }

    /// The textures of what [`PartAssets::load`] made.
    pub fn textures(content: &PartContent) -> Option<&TextureMap> {
        content.downcast_ref()
    }
}

impl PartAssets for PartTextures {
    fn load(&self, scene: &str) -> Result<PartContent, String> {
        let ids = self.own.get(scene).into_iter().flatten();
        let read = ids.map(|id| Ok((id.clone(), self.read(id)?)));
        Ok(Arc::new(read.collect::<Result<TextureMap, String>>()?))
    }
}
