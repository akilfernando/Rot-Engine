use super::{BuildFailure, BuildFailureKind, BuildRequest};
use rot_assets::{AssetStore, PrefabFile};
use rot_scene::component_scene::{
    ComponentScene, PrefabLibrary, ResolvedPrefab, SavedComponentPin,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Linked prefabs resolved for one scene, with every file they read pinned:
/// a prefab's inner prefabs are part of what the build cooks.
#[derive(Default)]
pub(super) struct PlacedPrefabs {
    sources: BTreeMap<String, ResolvedPrefab>,
    files: BTreeMap<String, PrefabFile>,
    /// Inner prefabs that are missing; their saved objects stay.
    warnings: Vec<String>,
}

impl PlacedPrefabs {
    pub(super) fn capture(
        source: &SavedComponentPin,
        store: Option<&AssetStore>,
    ) -> Result<Self, BuildFailure> {
        let ids: BTreeSet<_> = source
            .scene()
            .prefabs
            .values()
            .map(|link| &link.asset)
            .collect();
        if ids.is_empty() {
            return Ok(Self::default());
        }
        let store = store.ok_or_else(|| {
            BuildFailureKind::AssetUnavailable.detail("Linked prefabs need the project Assets.")
        })?;
        let (files, _) = store.read_existing_project_prefabs();
        let files: BTreeMap<_, _> = files
            .into_iter()
            .map(|file| (file.id.clone(), file))
            .collect();
        let mut library = PrefabLibrary::default();
        for file in files.values() {
            library.insert(file.id.clone(), file.source.clone(), file.bytes.clone());
        }
        let mut placed = Self::default();
        for (id, resolved) in library.resolve_many(ids.into_iter().map(String::as_str)) {
            let file = files.get(id).ok_or_else(|| {
                BuildFailureKind::AssetUnavailable
                    .detail(format!("Prefab asset {id:?} is unavailable."))
            })?;
            let resolved = resolved.map_err(|error| {
                BuildFailureKind::AssetUnavailable
                    .detail(format!("Prefab {}: {error}", file.source))
            })?;
            placed.warnings.extend(resolved.warnings.iter().cloned());
            for read in &resolved.files {
                placed
                    .files
                    .insert(read.clone(), files[read.as_str()].clone());
            }
            placed.sources.insert(id.to_owned(), resolved);
        }
        Ok(placed)
    }

    pub(super) fn materialize(
        &self,
        source: &SavedComponentPin,
    ) -> Result<ComponentScene, BuildFailure> {
        source
            .materialize_prefabs(|id| {
                self.sources
                    .get(id)
                    .map(|resolved| (resolved.hash.as_str(), &resolved.source))
            })
            .map_err(|error| {
                BuildFailureKind::AssetUnavailable
                    .detail(format!("Scene {}: {error}", source.scene().id))
            })
    }

    pub(super) fn refreshes(&self, source: &SavedComponentPin) -> bool {
        source.scene().prefabs.values().any(|placed| {
            self.sources
                .get(&placed.asset)
                .is_none_or(|resolved| resolved.hash != placed.source_hash)
        })
    }

    pub(super) fn files(&self) -> impl Iterator<Item = &PrefabFile> {
        self.files.values()
    }

    pub(super) fn warnings(&self) -> &[String] {
        &self.warnings
    }
}

pub(super) fn pins(request: &BuildRequest) -> Result<BTreeMap<String, PrefabFile>, BuildFailure> {
    fn collect(
        request: &BuildRequest,
        pins: &mut BTreeMap<String, PrefabFile>,
    ) -> Result<(), BuildFailure> {
        for file in request
            .placed_prefabs
            .files()
            .chain(request.script_prefabs.files())
            .chain(
                request
                    .addressed
                    .iter()
                    .flat_map(|addressed| addressed.prefabs()),
            )
        {
            match pins.get(&file.id) {
                Some(pin) if pin != file => {
                    return Err(BuildFailureKind::AssetUnavailable.detail(format!(
                        "Prefab {} changed while preparing the build.",
                        file.source
                    )))
                }
                Some(_) => {}
                None => {
                    pins.insert(file.id.clone(), file.clone());
                }
            }
        }
        if let Some((_, target)) = &request.transition {
            collect(target, pins)?;
        }
        if let Some((_, catalog)) = &request.catalog {
            for (_, scene) in catalog {
                collect(scene, pins)?;
            }
        }
        Ok(())
    }
    let mut pins = BTreeMap::new();
    collect(request, &mut pins)?;
    Ok(pins)
}

pub(super) fn verify(root: &Path, pins: &BTreeMap<String, PrefabFile>) -> Result<(), BuildFailure> {
    for file in pins.values() {
        rot_assets::verify_project_prefab(root, &file.source, &file.id, &file.bytes).map_err(
            |error| {
                BuildFailureKind::AssetUnavailable
                    .detail(format!("Prefab {}: {error}", file.source))
            },
        )?;
    }
    Ok(())
}
