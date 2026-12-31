//! What an object needs in the game: the files it names, and the prefabs and
//! scenes it can place, which need files of their own.
//!
//! One rule for all who ask. The editor collects the files of an addressed
//! asset with it, a build packs those, and a running game keeps in memory
//! what its objects still need.
use crate::component_scene::{
    scene_part_key, Component, ComponentScene, Geometry, ObjectNode, RuntimePrefab,
};
use crate::PropertyValue;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The files a set of assets is in, by asset ID.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AssetFiles {
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub meshes: BTreeSet<String>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub textures: BTreeSet<String>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub sounds: BTreeSet<String>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub clips: BTreeSet<String>,
}

impl AssetFiles {
    pub fn is_empty(&self) -> bool {
        let ids = [&self.meshes, &self.textures, &self.sounds, &self.clips];
        ids.iter().all(|ids| ids.is_empty())
    }

    pub fn ids(&self) -> impl Iterator<Item = &String> {
        let drawn = self.meshes.iter().chain(&self.textures);
        drawn.chain(&self.sounds).chain(&self.clips)
    }

    /// Those that `other` does not have.
    pub fn without(&self, other: &Self) -> Self {
        Self {
            meshes: &self.meshes - &other.meshes,
            textures: &self.textures - &other.textures,
            sounds: &self.sounds - &other.sounds,
            clips: &self.clips - &other.clips,
        }
    }

    /// Those that `other` has too.
    pub fn within(&self, other: &Self) -> Self {
        Self {
            meshes: &self.meshes & &other.meshes,
            textures: &self.textures & &other.textures,
            sounds: &self.sounds & &other.sounds,
            clips: &self.clips & &other.clips,
        }
    }

    pub fn extend(&mut self, other: &Self) {
        self.meshes.extend(other.meshes.iter().cloned());
        self.textures.extend(other.textures.iter().cloned());
        self.sounds.extend(other.sounds.iter().cloned());
        self.clips.extend(other.clips.iter().cloned());
    }

    /// Add the pictures and sounds that other languages have in place of
    /// those here.
    pub fn add_languages(&mut self, languages: &Languages) {
        for ids in [&mut self.textures, &mut self.sounds] {
            let others = ids.iter().filter_map(|id| languages.get(id));
            let others: Vec<_> = others.flatten().cloned().collect();
            ids.extend(others);
        }
    }
}

/// By picture or sound, those that other languages have in its place.
pub type Languages = BTreeMap<String, BTreeSet<String>>;

/// The files the objects of `scene` name, without those of the prefabs and
/// scenes baked in it. `given` are materials that a script gave to objects.
pub fn files_of_objects<'a>(
    scene: &'a ComponentScene,
    given: impl IntoIterator<Item = &'a String>,
) -> AssetFiles {
    let mut files = AssetFiles {
        sounds: scene.object_sound_references().assets,
        ..AssetFiles::default()
    };
    let clips = scene.object_animation_clip_ids().into_iter();
    files.clips.extend(clips.map(str::to_owned));
    let named = crate::material_script::object_script_asset_references;
    let mut materials: BTreeSet<&String> = scene.objects.iter().flat_map(named).collect();
    materials.extend(given);
    let mut mesh = |geometry: &Geometry| {
        if let Geometry::Imported { asset } = geometry {
            files.meshes.insert(asset.clone());
        }
    };
    for component in components(&scene.objects) {
        if let Some((geometry, material, levels)) = component.render_geometry() {
            mesh(geometry);
            levels.iter().for_each(|level| mesh(&level.geometry));
            materials.extend(material);
        }
    }
    for component in components(&scene.objects) {
        let textures = &mut files.textures;
        match component {
            Component::SpriteRenderer(sprite) => {
                files.meshes.extend(sprite.rig.clone());
                textures.extend(sprite.texture.clone());
            }
            Component::Tilemap(tilemap) => textures.extend(tilemap.texture.clone()),
            Component::ParticleSystem(system) => textures.extend(system.texture.clone()),
            Component::LineRenderer(line) => textures.extend(line.texture.clone()),
            Component::TrailRenderer(trail) => textures.extend(trail.texture.clone()),
            Component::UiImage(image) => textures.extend(image.texture.clone()),
            Component::LensFlare(flare) => textures.extend(flare.textures().cloned()),
            Component::Decal(decal) => {
                textures.extend(decal.texture.clone());
                textures.extend(decal.normal_texture.clone());
            }
            Component::Light {
                cookie: Some(cookie),
                ..
            } => textures.extend([cookie.texture.clone()]),
            Component::ReflectionProbe(probe) => textures.extend(probe.panorama.clone()),
            Component::LightProbeVolume(volume) => {
                let baked = volume.baked.as_ref();
                textures.extend(baked.map(|baked| baked.texture.clone()));
            }
            _ => {}
        }
    }
    let materials = materials.iter().filter_map(|id| scene.materials.get(*id));
    let textures = materials.flat_map(|material| material.texture_ids());
    files.textures.extend(textures.cloned());
    files
}

/// Every file that `scene` and the prefabs and scenes baked in it use.
pub fn files_of_scene(scene: &ComponentScene) -> AssetFiles {
    let mut files = files_of_objects(scene, []);
    for prefab in scene.runtime_prefabs.values() {
        files.extend(&files_of_objects(prefab.scene(), []));
    }
    let whole = [
        scene.sky_image.as_ref().map(|image| &image.texture),
        scene.baked_lighting.as_ref().map(|baked| &baked.texture),
        (scene.post_process.as_ref()).and_then(|post| post.color_lookup.texture.as_ref()),
    ];
    files.textures.extend(whole.into_iter().flatten().cloned());
    files
}

/// The prefabs and scenes that `objects` can place, by their key in a
/// scene's `runtime_prefabs`: those their scripts name, the scenes of World
/// Parts and the pieces of Breakables.
pub fn placed_by(objects: &[ObjectNode]) -> BTreeSet<String> {
    let pieces = crate::breakable::pieces_ids(objects).map(str::to_owned);
    let mut placed: BTreeSet<String> = pieces.collect();
    for component in components(objects) {
        match component {
            Component::WorldPart(part) => placed.extend(part.scene.as_deref().map(scene_part_key)),
            Component::Script { binding, .. } => {
                for value in binding.properties.values() {
                    let key = |file: &String| scene_part_key(file);
                    match value {
                        PropertyValue::PrefabRef(id) => placed.extend(id.clone()),
                        PropertyValue::PrefabList(ids) => {
                            placed.extend(ids.iter().flatten().cloned());
                        }
                        PropertyValue::SceneRef(file) => placed.extend(file.as_ref().map(key)),
                        PropertyValue::SceneList(files) => {
                            placed.extend(files.iter().flatten().map(key));
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    placed
}

fn components(objects: &[ObjectNode]) -> impl Iterator<Item = &Component> {
    let components = objects.iter().flat_map(|object| &object.components);
    components.map(|component| &component.kind)
}

/// The files each prefab and scene baked in a document needs, with those of
/// all it can place in turn.
#[derive(Clone, Debug, Default)]
pub struct PlacedNeeds {
    by_key: BTreeMap<String, AssetFiles>,
    languages: Languages,
}

impl PlacedNeeds {
    pub fn of(prefabs: &BTreeMap<String, RuntimePrefab>, languages: Languages) -> Self {
        let own: BTreeMap<&String, (AssetFiles, BTreeSet<String>)> = prefabs
            .iter()
            .map(|(key, prefab)| {
                let mut files = files_of_objects(prefab.scene(), []);
                files.add_languages(&languages);
                (key, (files, placed_by(&prefab.scene().objects)))
            })
            .collect();
        let reached = |from: &String| {
            let mut files = AssetFiles::default();
            let (mut seen, mut next) = (BTreeSet::new(), vec![from]);
            while let Some(key) = next.pop() {
                let Some((names, places)) = own.get(key).filter(|_| seen.insert(key)) else {
                    continue;
                };
                files.extend(names);
                next.extend(places);
            }
            files
        };
        Self {
            by_key: (own.keys())
                .map(|key| ((*key).clone(), reached(key)))
                .collect(),
            languages,
        }
    }

    /// What the prefab or scene `key` needs, itself and with all it can
    /// place.
    pub fn get(&self, key: &str) -> Option<&AssetFiles> {
        self.by_key.get(key)
    }

    /// What the objects of a running scene need: the files they name, and
    /// those of the prefabs and scenes here that they can place.
    pub fn of_objects<'a>(
        &self,
        scene: &'a ComponentScene,
        given: impl IntoIterator<Item = &'a String>,
    ) -> AssetFiles {
        let mut files = files_of_objects(scene, given);
        files.add_languages(&self.languages);
        for key in placed_by(&scene.objects) {
            if let Some(needs) = self.by_key.get(&key) {
                files.extend(needs);
            }
        }
        files
    }
}

#[cfg(test)]
#[path = "asset_needs_tests.rs"]
mod tests;
