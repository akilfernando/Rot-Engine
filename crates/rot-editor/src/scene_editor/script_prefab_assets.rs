use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use rot_assets::{AssetStore, PrefabFile};
use rot_scene::component_scene::{
    Component, ComponentScene, PrefabLibrary, PrefabSource, RuntimePrefab, ScriptFile,
};
use rot_scene::PropertyValue;

/// Prefab files reachable by saved Script references. Pin the sidecars and
/// bytes alongside the other resources used by a build or a Play Check.
/// Each source is flat: the prefabs inside it are resolved and their files
/// pinned too.
#[derive(Default)]
pub(super) struct ScriptPrefabs {
    root: Option<PathBuf>,
    sources: BTreeMap<String, (PrefabFile, PrefabSource)>,
    inner: BTreeMap<String, PrefabFile>,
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
        let files: BTreeMap<_, _> = files
            .into_iter()
            .map(|file| (file.id.clone(), file))
            .collect();
        let mut library = PrefabLibrary::default();
        for file in files.values() {
            library.insert(file.id.clone(), file.source.clone(), file.bytes.clone());
        }
        let mut sources = BTreeMap::new();
        let mut inner = BTreeMap::new();
        while let Some(id) = pending.pop_first() {
            if sources.contains_key(&id) {
                continue;
            }
            let file = files
                .get(&id)
                .ok_or_else(|| format!("Prefab asset {id:?} is unavailable."))?;
            let resolved = library
                .resolve(&id)
                .map_err(|error| format!("Prefab {}: {error}", file.source))?;
            pending.extend(declarations.references(resolved.source.scene()));
            for read in resolved.files.iter().filter(|read| **read != id) {
                inner.insert(read.clone(), files[read].clone());
            }
            sources.insert(id, (file.clone(), resolved.source));
        }
        Ok(Self {
            root: Some(store.root().into()),
            sources,
            inner,
        })
    }

    pub(super) fn is_empty(&self) -> bool {
        self.sources.is_empty()
    }

    pub(super) fn verify(&self) -> Result<(), String> {
        let Some(root) = self.root.as_deref() else {
            return Ok(());
        };
        for file in self.files() {
            verify(root, file)?;
        }
        Ok(())
    }

    pub(super) fn identities(&self) -> impl Iterator<Item = (&str, &str)> {
        self.files()
            .map(|file| (file.id.as_str(), file.hash.as_str()))
    }

    pub(super) fn files(&self) -> impl Iterator<Item = &PrefabFile> {
        self.sources
            .values()
            .map(|(file, _)| file)
            .chain(self.inner.values())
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

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use rot_scene::component_scene::{ComponentSession, ObjectNode, PrefabLibrary, ScriptMovement};
    use rot_scene::{BehaviorBinding, BindingTarget, Scene, Session, Transform};
    use std::fs;

    pub(in crate::scene_editor) fn object(id: &str, parent: Option<&str>) -> ObjectNode {
        ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: id.into(),
            name: id.into(),
            parent: parent.map(str::to_owned),
            enabled: true,
            transform: Transform::default(),
            components: Vec::new(),
        }
    }

    /// Write `Assets/Door.prefab` (a door with a panel) and
    /// `Assets/House.prefab` holding that door, then grow the door's panel
    /// on disk, as an edit made after the house was saved. Returns the
    /// house's resolved source as it was before the door changed.
    pub(in crate::scene_editor) fn nested_prefabs(root: &Path) -> (String, PrefabSource) {
        let mut demo = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        demo.objects[1].parent = Some("left".into());
        let door = PrefabSource::from_selection(&demo, "left").unwrap();
        let door_bytes = door.bytes().unwrap();
        rot_assets::publish_project_prefab(
            root,
            "Assets/Door.prefab",
            "door",
            None,
            Some(&door_bytes),
        )
        .unwrap();
        let mut library = PrefabLibrary::default();
        library.insert("door", "Assets/Door.prefab", door_bytes.clone().into());
        let mut plain =
            ComponentScene::from_legacy(&Session::new(Scene::empty("plain")).unwrap()).unwrap();
        plain.objects.push(object("house", None));
        let house = PrefabSource::from_selection(&plain, "house").unwrap();
        let mut draft = ComponentSession::prefab_draft(house);
        let resolved = library.resolve("door").unwrap();
        draft
            .place_prefab(
                0,
                "door".into(),
                resolved.hash,
                &resolved.source,
                "front-door",
                Transform::default(),
                Some("house".into()),
            )
            .unwrap();
        let mut house_bytes = Vec::new();
        draft.scene().write_json(&mut house_bytes).unwrap();
        rot_assets::publish_project_prefab(
            root,
            "Assets/House.prefab",
            "house",
            None,
            Some(&house_bytes),
        )
        .unwrap();
        library.insert("house", "Assets/House.prefab", house_bytes.into());
        let before = library.resolve("house").unwrap();

        let mut grown = door.scene().clone();
        grown.objects[1].transform.scale = [1., 3., 1.];
        let mut grown_bytes = Vec::new();
        grown.write_json(&mut grown_bytes).unwrap();
        rot_assets::publish_project_prefab(
            root,
            "Assets/Door.prefab",
            "door",
            Some(&door_bytes),
            Some(&grown_bytes),
        )
        .unwrap();
        (before.hash, before.source)
    }

    pub(in crate::scene_editor) fn grown_panels(scene: &ComponentScene) -> usize {
        scene
            .objects
            .iter()
            .filter(|object| object.transform.scale == [1., 3., 1.])
            .count()
    }

    #[test]
    fn a_lua_spawn_of_the_outer_prefab_holds_the_current_inner_prefab() {
        let temporary_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
        fs::create_dir_all(&temporary_root).unwrap();
        let folder = tempfile::Builder::new()
            .prefix("nested-prefab-spawn-")
            .tempdir_in(temporary_root.canonicalize().unwrap())
            .unwrap();
        let root = folder.path();
        nested_prefabs(root);
        let store = AssetStore::open(root).unwrap();

        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("spawn")).unwrap()).unwrap();
        scene.objects.push(object("spawner", None));
        scene.script_files.insert(
            "spawner-src".into(),
            ScriptFile {
                asset_id: "asset-spawner-src".into(),
                path: "Assets/spawner.lua".into(),
                text: r#"
                return {
                    properties = { house = "prefab" },
                    on_start = function(pose, props, host)
                        host.spawn(props.house, pose)
                    end,
                }
                "#
                .into(),
            },
        );
        scene.objects[0]
            .components
            .push(rot_scene::component_scene::ComponentInstance {
                id: "spawner-script".into(),
                enabled: true,
                kind: Component::Script {
                    binding: BehaviorBinding {
                        target: BindingTarget::Object("spawner".into()),
                        source_id: "spawner-src".into(),
                        enabled: true,
                        properties: BTreeMap::from([(
                            "house".into(),
                            PropertyValue::PrefabRef(Some("house".into())),
                        )]),
                        state_defaults: BTreeMap::new(),
                        commands: BTreeMap::new(),
                    },
                    source_kind: None,
                    movement: ScriptMovement::Ordinary,
                },
            });

        let prefabs = ScriptPrefabs::capture(&scene, Some(&store)).unwrap();
        prefabs.verify().unwrap();
        let pinned: BTreeSet<_> = prefabs.files().map(|file| file.id.as_str()).collect();
        assert_eq!(pinned, BTreeSet::from(["door", "house"]));
        let authored = prefabs.authored(&scene).unwrap();
        assert!(authored.runtime_prefabs["house"].scene().prefabs.is_empty());
        let mut engine = rot_behavior::Engine::new(rot_behavior::Limits::default()).unwrap();
        let mut run = engine.reset_component(&authored, 0).unwrap();
        engine.step(&mut run).unwrap();
        let spawned = run.component_scene().unwrap();
        assert_eq!(spawned.objects.len(), 4, "spawner, house, door, panel");
        assert_eq!(
            grown_panels(spawned),
            1,
            "the spawned house holds the current door"
        );
    }
}
