use super::{CreationManifest, ResourceRoot, RuntimeScene, DESCRIPTOR_NAME};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Component, Path},
};

pub const SCENE_CATALOG_NAME: &str = "scenes-in-build.json";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuildScene {
    pub scene_id: String,
    pub file: String,
    pub manifest: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneCatalog {
    version: u32,
    pub scenes: Vec<BuildScene>,
}

impl SceneCatalog {
    pub fn new(scenes: Vec<BuildScene>) -> Result<Self, String> {
        let catalog = Self { version: 1, scenes };
        catalog.validate()?;
        Ok(catalog)
    }

    fn validate(&self) -> Result<(), String> {
        if self.version != 1 || self.scenes.is_empty() {
            return Err("Scenes in Build requires a version 1 nonempty scene list".into());
        }
        let mut aliases = BTreeMap::new();
        let mut manifests = BTreeSet::new();
        for (index, scene) in self.scenes.iter().enumerate() {
            rot_scene::validate_id(&scene.scene_id).map_err(|e| e.to_string())?;
            let file = Path::new(&scene.file);
            if !file
                .components()
                .all(|part| matches!(part, Component::Normal(_)))
                || scene.file.contains(['\\', ':'])
                || scene.file.chars().any(char::is_control)
                || scene
                    .file
                    .split('/')
                    .any(|part| part.is_empty() || part == ".")
            {
                return Err(format!("Invalid build scene file {:?}", scene.file));
            }
            let name = scene.file.rsplit('/').next().unwrap_or("");
            // The editor also opens scene.json and explicitly selected custom filenames.
            let stem = name.strip_suffix(".scene.json").unwrap_or(name);
            for alias in [scene.scene_id.as_str(), &scene.file, name, stem] {
                if aliases
                    .insert(alias, index)
                    .is_some_and(|existing| existing != index)
                {
                    return Err(format!("Ambiguous build scene name {alias:?}"));
                }
            }
            let valid_manifest = if index == 0 {
                scene.manifest == DESCRIPTOR_NAME
            } else {
                scene.manifest == super::STARTUP_TARGET_MANIFEST
                    || scene.manifest == format!("scenes/{index}/app.json")
            };
            if !valid_manifest || !manifests.insert(&scene.manifest) {
                return Err(format!("Invalid build scene manifest {:?}", scene.manifest));
            }
        }
        Ok(())
    }

    /// Older builds carry their scene IDs and optional Start Button route, but no source filenames.
    pub fn from_startup(startup_id: &str, route: Option<&super::StartupTransition>) -> Self {
        let entry = |id: &str, manifest: &str| BuildScene {
            scene_id: id.into(),
            file: id.into(),
            manifest: manifest.into(),
        };
        let mut scenes = vec![entry(startup_id, DESCRIPTOR_NAME)];
        if let Some(route) = route {
            scenes.push(entry(
                &route.target_scene_id,
                super::STARTUP_TARGET_MANIFEST,
            ));
        }
        Self { version: 1, scenes }
    }

    pub fn load(root: &ResourceRoot, startup_id: &str) -> Result<Option<Self>, String> {
        let Some(bytes) = root.read_optional(SCENE_CATALOG_NAME, super::MAX_DESCRIPTOR_BYTES)?
        else {
            return Ok(None);
        };
        let catalog: Self = serde_json::from_slice(&bytes)
            .map_err(|error| format!("Invalid {SCENE_CATALOG_NAME}: {error}"))?;
        catalog.validate()?;
        if catalog.scenes[0].scene_id != startup_id {
            return Err("Scenes in Build first entry differs from the startup scene".into());
        }
        Ok(Some(catalog))
    }
}

impl BuildScene {
    pub fn load_destination(
        &self,
        root: &ResourceRoot,
    ) -> Result<(ResourceRoot, CreationManifest, RuntimeScene), String> {
        let descriptor = root.resolve(&self.manifest)?;
        let directory = Path::new(&self.manifest)
            .parent()
            .ok_or("Missing scene resource directory")?;
        let resources = if directory.as_os_str().is_empty() {
            root.clone()
        } else {
            ResourceRoot::new(root.resolve(directory)?)?
        };
        if resources.resolve(DESCRIPTOR_NAME)? != descriptor {
            return Err("Build scene manifest differs from the scene resource directory".into());
        }
        let manifest = CreationManifest::load(&resources)?;
        let scene = manifest.load_runtime_scene(&resources)?;
        if self.scene_id != scene.scene().id {
            return Err(format!(
                "Expected scene {:?} at {}",
                self.scene_id, self.manifest
            ));
        }
        Ok((resources, manifest, scene))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn entry(scene_id: &str, file: &str, manifest: &str) -> BuildScene {
        BuildScene {
            scene_id: scene_id.into(),
            file: file.into(),
            manifest: manifest.into(),
        }
    }
    #[test]
    fn catalog_preserves_order_and_rejects_ambiguous_or_escaping_entries() {
        let title = entry("title", "title.scene.json", "app.json");
        let level = entry("trail", "courses/path.scene.json", "scenes/1/app.json");
        assert!(SceneCatalog::new(vec![entry("world", "scene.json", "app.json")]).is_ok());
        let catalog = SceneCatalog::new(vec![title.clone(), level.clone()]).unwrap();
        assert_eq!(catalog.scenes[1].file, "courses/path.scene.json");
        for invalid in [
            entry("trail", "../path.scene.json", "scenes/1/app.json"),
            entry("trail", "./path.scene.json", "scenes/1/app.json"),
            entry("trail", "course\\path.scene.json", "scenes/1/app.json"),
            entry("title", "path.scene.json", "scenes/1/app.json"),
            entry("trail", "course/title.scene.json", "scenes/1/app.json"),
            entry("trail", "path.scene.json", "../elsewhere/app.json"),
        ] {
            assert!(SceneCatalog::new(vec![title.clone(), invalid]).is_err());
        }
        assert!(SceneCatalog::new(vec![level]).is_err());
    }
}
