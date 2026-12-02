use super::{BuildFailure, BuildFailureKind, BuildRequest};
use rot_assets::{AssetStore, PrefabFile};
use rot_scene::component_scene::{ComponentScene, PrefabSource, SavedComponentPin};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Default)]
pub(super) struct PlacedPrefabs(BTreeMap<String, (PrefabFile, PrefabSource)>);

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
        let mut files: BTreeMap<_, _> = files
            .into_iter()
            .map(|file| (file.id.clone(), file))
            .collect();
        ids.into_iter()
            .map(|id| {
                let file = files.remove(id).ok_or_else(|| {
                    BuildFailureKind::AssetUnavailable
                        .detail(format!("Prefab asset {id:?} is unavailable."))
                })?;
                let prefab = PrefabSource::read_json(&file.bytes).map_err(|error| {
                    BuildFailureKind::AssetUnavailable
                        .detail(format!("Prefab {}: {error}", file.source))
                })?;
                Ok((id.clone(), (file, prefab)))
            })
            .collect::<Result<_, _>>()
            .map(Self)
    }

    pub(super) fn materialize(
        &self,
        source: &SavedComponentPin,
    ) -> Result<ComponentScene, BuildFailure> {
        source
            .materialize_prefabs(|id| {
                self.0
                    .get(id)
                    .map(|(file, prefab)| (file.hash.as_str(), prefab))
            })
            .map_err(|error| {
                BuildFailureKind::AssetUnavailable
                    .detail(format!("Scene {}: {error}", source.scene().id))
            })
    }

    pub(super) fn files(&self) -> impl Iterator<Item = &PrefabFile> {
        self.0.values().map(|(file, _)| file)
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
