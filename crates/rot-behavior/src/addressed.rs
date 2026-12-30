//! The assets a game can load by address: what each brings, the documents
//! that place them, and what reads their files.
//!
//! The editor's Play and a build make the same [`Addressed`] and give it to
//! the engine, which adds the documents to every scene it starts. So a script
//! finds the same assets in both. The documents are in memory at all times;
//! meshes, textures and sounds come when a script loads them
//! (`asset_loads.rs`).
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use rot_assets::AddressKind;
use rot_scene::component_edit::CarriedAssets;
use rot_scene::component_scene::ComponentScene;
use serde::{Deserialize, Serialize};

use crate::part_assets::{AssetFiles, PartContent};

/// One asset with an address, and all that comes with it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AddressedAsset {
    /// As the creator wrote it.
    pub address: String,
    pub kind: AddressKind,
    pub id: String,
    /// The prefabs and scenes it can place, by their key in a scene's
    /// `runtime_prefabs`: itself and those its scripts name.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub prefabs: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "AssetFiles::is_empty")]
    pub files: AssetFiles,
}

impl AddressedAsset {
    pub fn new(address: String, kind: AddressKind, id: String) -> Self {
        Self {
            address,
            kind,
            id,
            prefabs: BTreeSet::new(),
            files: AssetFiles::default(),
        }
    }
}

/// Reads the files of addressed assets.
pub trait AddressedFiles: Send + Sync {
    /// Read and decode `files`, but for those the running scene has at all
    /// times. Called on another thread, and the tick that needs them waits.
    /// Files that are in memory are shared, not read again. `Err` is what a
    /// script is told.
    fn load(&self, files: &AssetFiles) -> Result<Arc<PartContent>, String>;
}

/// Everything in a game that has an address.
pub struct Addressed {
    /// By [`rot_assets::address_key`].
    assets: BTreeMap<String, AddressedAsset>,
    /// Why an address cannot be loaded, by the same key.
    problems: BTreeMap<String, String>,
    /// Holds the prefabs, materials and Animation Clips.
    documents: Arc<ComponentScene>,
    files: Arc<dyn AddressedFiles>,
}

impl std::fmt::Debug for Addressed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Addressed({} assets)", self.assets.len())
    }
}

/// The IDs of the documents a scene has only because of an address.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Joined {
    pub(crate) prefabs: BTreeSet<String>,
    pub(crate) materials: BTreeSet<String>,
    clips: BTreeSet<String>,
    sequences: BTreeSet<String>,
    physics_materials: BTreeSet<String>,
}

impl Joined {
    /// Those that `scene` does not have.
    pub(crate) fn missing_in(&self, scene: &ComponentScene) -> Self {
        fn missing<T>(ids: &BTreeSet<String>, map: &BTreeMap<String, T>) -> BTreeSet<String> {
            let missing = ids.iter().filter(|id| !map.contains_key(*id));
            missing.cloned().collect()
        }
        Self {
            prefabs: missing(&self.prefabs, &scene.runtime_prefabs),
            materials: missing(&self.materials, &scene.materials),
            clips: missing(&self.clips, &scene.animation_clips),
            sequences: missing(&self.sequences, &scene.timeline_sequences),
            physics_materials: missing(&self.physics_materials, &scene.physics_materials),
        }
    }

    /// Take the documents out of `scene`, which then has only its own.
    pub fn leave(&self, scene: &mut ComponentScene) {
        let own = |ids: &BTreeSet<String>, id: &String| !ids.contains(id);
        scene.runtime_prefabs.retain(|id, _| own(&self.prefabs, id));
        scene.materials.retain(|id, _| own(&self.materials, id));
        scene.animation_clips.retain(|id, _| own(&self.clips, id));
        scene
            .timeline_sequences
            .retain(|id, _| own(&self.sequences, id));
        let physics = &mut scene.physics_materials;
        physics.retain(|id, _| own(&self.physics_materials, id));
    }
}

pub(crate) fn nobody_has(address: &str) -> String {
    format!("No asset has the address {address:?}.")
}

impl Addressed {
    pub fn new(
        assets: impl IntoIterator<Item = AddressedAsset>,
        problems: BTreeMap<String, String>,
        documents: Arc<ComponentScene>,
        files: Arc<dyn AddressedFiles>,
    ) -> Self {
        let assets = assets.into_iter();
        Self {
            assets: assets
                .map(|asset| (rot_assets::address_key(&asset.address), asset))
                .collect(),
            problems,
            documents,
            files,
        }
    }

    /// The same assets for another scene, whose files `files` reads.
    pub fn with_files(&self, files: Arc<dyn AddressedFiles>) -> Self {
        Self {
            assets: self.assets.clone(),
            problems: self.problems.clone(),
            documents: Arc::clone(&self.documents),
            files,
        }
    }

    /// Give `scene` the documents it lacks. What it has itself stays: the
    /// scene's own assets are in memory with it. `with_objects` are those
    /// that objects kept from the scene before brought along.
    pub(crate) fn join(&self, scene: &mut ComponentScene, with_objects: &Joined) -> Joined {
        fn add<T: Clone>(
            from: &BTreeMap<String, T>,
            to: &mut BTreeMap<String, T>,
            brought: &BTreeSet<String>,
        ) -> BTreeSet<String> {
            let mut joined = BTreeSet::new();
            for (id, value) in from {
                if !to.contains_key(id) || brought.contains(id) {
                    to.insert(id.clone(), value.clone());
                    joined.insert(id.clone());
                }
            }
            joined
        }
        let (all, with) = (&self.documents, with_objects);
        Joined {
            prefabs: add(
                &all.runtime_prefabs,
                &mut scene.runtime_prefabs,
                &with.prefabs,
            ),
            materials: add(&all.materials, &mut scene.materials, &with.materials),
            clips: add(
                &all.animation_clips,
                &mut scene.animation_clips,
                &with.clips,
            ),
            sequences: add(
                &all.timeline_sequences,
                &mut scene.timeline_sequences,
                &with.sequences,
            ),
            physics_materials: add(
                &all.physics_materials,
                &mut scene.physics_materials,
                &with.physics_materials,
            ),
        }
    }

    pub(crate) fn get(&self, key: &str) -> Option<&AddressedAsset> {
        self.assets.get(key)
    }

    /// The asset at an address with its key, or why there is none, in words
    /// for the script that asked.
    pub(crate) fn find(&self, address: &str) -> Result<(&str, &AddressedAsset), String> {
        let key = rot_assets::address_key(address);
        match (self.assets.get_key_value(&key), self.problems.get(&key)) {
            (Some((key, asset)), _) => Ok((key, asset)),
            (None, Some(problem)) => Err(problem.clone()),
            (None, None) => Err(nobody_has(address)),
        }
    }

    /// The addresses that begin with `prefix`, in order.
    pub fn starting(&self, prefix: &str) -> Vec<&str> {
        let prefix = prefix.to_lowercase();
        let assets = self.assets.range(prefix.clone()..);
        assets
            .take_while(|(key, _)| key.starts_with(&prefix))
            .map(|(_, asset)| asset.address.as_str())
            .collect()
    }

    /// The key of the asset that brings a prefab: the prefab itself when it
    /// has an address, or one whose scripts place it.
    pub(crate) fn bringing(&self, prefab: &str) -> Option<(&str, &AddressedAsset)> {
        let assets = || self.assets.iter();
        let own = assets().find(|(_, asset)| asset.id == prefab);
        let found = own.or_else(|| assets().find(|(_, asset)| asset.prefabs.contains(prefab)));
        found.map(|(key, asset)| (key.as_str(), asset))
    }

    pub(crate) fn files(&self) -> Arc<dyn AddressedFiles> {
        Arc::clone(&self.files)
    }

    /// What a component can name while the asset `key` is loaded.
    pub(crate) fn carried(&self, key: &str) -> CarriedAssets {
        let mut carried = CarriedAssets::default();
        let Some(asset) = self.assets.get(key) else {
            return carried;
        };
        for prefab in &asset.prefabs {
            if let Some(prefab) = self.documents.runtime_prefabs.get(prefab) {
                carried.extend(&CarriedAssets::of(prefab.scene()));
            }
        }
        let id = asset.id.clone();
        match asset.kind {
            AddressKind::Mesh => {
                carried.meshes.insert(id);
            }
            AddressKind::Texture => {
                carried.pictures.insert(id.clone());
                carried.normal_maps.insert(id);
            }
            AddressKind::Material => {
                carried.materials.insert(id);
            }
            AddressKind::Sound => {
                carried.sounds.insert(id);
            }
            AddressKind::Prefab | AddressKind::Clip => {}
        }
        carried
    }
}

impl crate::Engine {
    /// The assets every later scene can load by address.
    pub fn set_addressed(&mut self, addressed: Option<Arc<Addressed>>) {
        self.addressed = addressed;
    }
}

/// The files the objects of a running scene name. `materials` are those that
/// scripts gave to Mesh Renderers.
pub(crate) fn named_by<'a>(
    scene: &'a ComponentScene,
    materials: impl Iterator<Item = &'a String>,
) -> AssetFiles {
    let mut carried = CarriedAssets::of_objects(scene);
    carried.materials.extend(materials.cloned());
    let drawn = carried.materials.iter();
    let drawn = drawn.filter_map(|id| scene.materials.get(id));
    let mut textures: BTreeSet<String> = drawn
        .flat_map(|material| material.texture_ids().cloned())
        .collect();
    textures.extend(carried.pictures);
    textures.extend(carried.normal_maps);
    let clips = scene.object_animation_clip_ids().into_iter();
    AssetFiles {
        meshes: carried.meshes,
        textures,
        sounds: carried.sounds,
        clips: clips.map(str::to_owned).collect(),
    }
}
