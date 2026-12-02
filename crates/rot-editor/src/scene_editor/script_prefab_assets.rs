use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use rot_assets::{AssetStore, PrefabFile};
use rot_scene::component_scene::{
    Component, ComponentScene, PrefabSource, RuntimePrefab, ScriptFile,
};
use rot_scene::PropertyValue;

/// Prefab files reachable by saved Script references. Pin the sidecars and
/// bytes alongside the other resources used by a build or a Play Check.
#[derive(Default)]
pub(super) struct ScriptPrefabs {
    root: Option<PathBuf>,
    sources: BTreeMap<String, (PrefabFile, PrefabSource)>,
}

impl ScriptPrefabs {
    pub(super) fn capture(
        scene: &ComponentScene,
        assets: Option<&AssetStore>,
    ) -> Result<Self, String> {
        if references(scene, |_| None).is_empty() {
            return Ok(Self::default());
        }
        let store = assets.ok_or("Prefab references need the project Assets.")?;
        let mut declarations = Declarations::new(store);
        let mut pending = declarations.references(scene);
        if pending.is_empty() {
            return Ok(Self::default());
        }
        let (files, _) = store.read_project_prefabs();
        let mut files: BTreeMap<_, _> = files
            .into_iter()
            .map(|file| (file.id.clone(), file))
            .collect();
        let mut sources = BTreeMap::new();
        while let Some(id) = pending.pop_first() {
            if sources.contains_key(&id) {
                continue;
            }
            let file = files
                .remove(&id)
                .ok_or_else(|| format!("Prefab asset {id:?} is unavailable."))?;
            let source = PrefabSource::read_json(&file.bytes)
                .map_err(|error| format!("Prefab {}: {error}", file.source))?;
            pending.extend(declarations.references(source.scene()));
            sources.insert(id, (file, source));
        }
        Ok(Self {
            root: Some(store.root().into()),
            sources,
        })
    }

    pub(super) fn is_empty(&self) -> bool {
        self.sources.is_empty()
    }

    pub(super) fn verify(&self) -> Result<(), String> {
        let Some(root) = self.root.as_deref() else {
            return Ok(());
        };
        for (file, _) in self.sources.values() {
            verify(root, file)?;
        }
        Ok(())
    }

    pub(super) fn identities(&self) -> impl Iterator<Item = (&str, &str)> {
        self.files()
            .map(|file| (file.id.as_str(), file.hash.as_str()))
    }

    pub(super) fn files(&self) -> impl Iterator<Item = &PrefabFile> {
        self.sources.values().map(|(file, _)| file)
    }

    pub(super) fn scripts(&self) -> impl Iterator<Item = &str> {
        self.sources
            .values()
            .flat_map(|(_, source)| source.scene().script_asset_ids())
    }

    pub(super) fn authored(&self, scene: &ComponentScene) -> Result<ComponentScene, String> {
        let mut scene = scene.clone();
        for (id, (_, source)) in &self.sources {
            let prefab = RuntimePrefab::new(id, source.scene().clone())
                .map_err(|error| error.to_string())?;
            scene.runtime_prefabs.insert(id.clone(), prefab);
        }
        Ok(scene)
    }

    pub(super) fn bake(
        &self,
        scene: &mut ComponentScene,
        files: &BTreeMap<String, ScriptFile>,
    ) -> Result<(), String> {
        for (id, (file, source)) in &self.sources {
            let mut document = source.scene().clone();
            let scripts = document
                .script_asset_ids()
                .into_iter()
                .map(|script| {
                    files
                        .get(script)
                        .cloned()
                        .map(|file| (script.to_owned(), file))
                        .ok_or_else(|| {
                            format!("Lua asset {script} is unavailable in {}.", file.source)
                        })
                })
                .collect::<Result<_, _>>()?;
            document
                .bake_script_assets(scripts)
                .map_err(|error| error.to_string())?;
            let prefab = RuntimePrefab::new(id, document).map_err(|error| error.to_string())?;
            scene.runtime_prefabs.insert(id.clone(), prefab);
        }
        Ok(())
    }
}

struct Declarations<'a> {
    store: &'a AssetStore,
    files: std::cell::OnceCell<BTreeMap<String, ScriptFile>>,
    // None preserves compatibility with older files that used an untyped table.
    names: BTreeMap<String, Option<BTreeSet<String>>>,
}

impl<'a> Declarations<'a> {
    fn new(store: &'a AssetStore) -> Self {
        Self {
            store,
            files: Default::default(),
            names: BTreeMap::new(),
        }
    }

    fn references(&mut self, scene: &ComponentScene) -> BTreeSet<String> {
        references(scene, |id| {
            self.names
                .entry(id.to_owned())
                .or_insert_with(|| {
                    let (info, script) = self.store.ready_script(id)?;
                    let file = super::script_assets::source(id, &info.source, script.to_string());
                    let files = self.files.get_or_init(|| {
                        super::script_assets::module_ids(self.store)
                            .filter_map(|id| {
                                let (info, text) = self.store.ready_script(id)?;
                                Some((
                                    info.source.clone(),
                                    super::script_assets::source(
                                        id,
                                        &info.source,
                                        text.to_string(),
                                    ),
                                ))
                            })
                            .collect()
                    });
                    rot_behavior::inspect_script_properties(&file, files.clone())
                        .ok()
                        .flatten()
                        .map(|fields| {
                            fields
                                .into_iter()
                                .filter_map(|(name, value)| {
                                    matches!(value, PropertyValue::PrefabRef(_)).then_some(name)
                                })
                                .collect()
                        })
                })
                .as_ref()
                .cloned()
        })
    }
}

fn references(
    scene: &ComponentScene,
    mut declared: impl FnMut(&str) -> Option<BTreeSet<String>>,
) -> BTreeSet<String> {
    let mut refs = BTreeSet::new();
    for component in scene.objects.iter().flat_map(|object| &object.components) {
        let Component::Script {
            binding,
            source_kind,
            ..
        } = &component.kind
        else {
            continue;
        };
        let values = binding
            .properties
            .iter()
            .filter_map(|(name, value)| match value {
                PropertyValue::PrefabRef(Some(id)) => Some((name, id)),
                _ => None,
            });
        let mut values = values.peekable();
        if values.peek().is_none() {
            continue;
        }
        let names = source_kind.and_then(|_| declared(&binding.source_id));
        refs.extend(
            values
                .filter(|(name, _)| {
                    names
                        .as_ref()
                        .is_none_or(|names| names.contains(name.as_str()))
                })
                .map(|(_, id)| id.clone()),
        );
    }
    refs
}

fn verify(root: &Path, file: &PrefabFile) -> Result<(), String> {
    rot_assets::verify_project_prefab(root, &file.source, &file.id, &file.bytes)
        .map_err(|error| format!("Prefab {}: {error}", file.source))
}
