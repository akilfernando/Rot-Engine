use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use rot_assets::{AssetStore, PrefabFile};
use rot_scene::animation_clip::{clip_ids, AnimationClip};
use rot_scene::component_scene::{
    Component, ComponentScene, PrefabLibrary, PrefabSource, RuntimePrefab, ScriptFile,
};
use rot_scene::physics_material::{physics_material_ids, PhysicsMaterial};
use rot_scene::timeline_sequence::{sequence_ids, TimelineSequence};
use rot_scene::PropertyValue;

/// Prefab files and saved scenes reachable by saved Script references, and
/// the prefabs Breakables turn into. Pin
/// the sidecars and bytes alongside the other resources used by a build or a
/// Play Check. Each source is flat: the prefabs inside it are resolved and
/// their files pinned too. A scene named by a `SceneRef` is read from its
/// saved file, as `host.load_scene` reads it, and baked as a group.
#[derive(Default)]
pub(super) struct ScriptPrefabs {
    root: Option<PathBuf>,
    read_only: bool,
    sources: BTreeMap<String, (PrefabFile, PrefabSource)>,
    inner: BTreeMap<String, PrefabFile>,
    /// Scene parts by file name: the content hash and the saved scene.
    scenes: BTreeMap<String, (String, ComponentScene)>,
    /// The scenes open beside this one, by file name, as the editor shows
    /// them. The start of Play adds them.
    open: BTreeMap<String, ComponentScene>,
    /// Inner prefabs that are missing; their saved objects stay.
    warnings: Vec<String>,
    /// Animation Clips the scene, its prefabs and its parts play, by asset
    /// ID, with each file's hash. A clip that is missing or cannot be read
    /// is left out; its player warns in the Console and plays nothing.
    clips: BTreeMap<String, (String, AnimationClip)>,
    /// Timeline files the same scenes play, by asset ID, with each file's
    /// hash, read as clips are.
    sequences: BTreeMap<String, (String, TimelineSequence)>,
    /// Physics Material files the same scenes' Colliders name, by asset ID,
    /// with each file's hash. A missing or unreadable file is left out, and
    /// Play stops with an error naming it.
    physics_materials: BTreeMap<String, (String, PhysicsMaterial)>,
    /// What each captured prefab and scene part can place in turn, by its
    /// key in `runtime_prefabs`.
    places: BTreeMap<String, BTreeSet<String>>,
}

impl ScriptPrefabs {
    pub(super) fn capture(
        scene: &ComponentScene,
        assets: Option<&AssetStore>,
    ) -> Result<Self, String> {
        Self::capture_with(scene, &[], assets, false)
    }

    pub(super) fn capture_with_open_scenes(
        scene: &ComponentScene,
        open: &[crate::behavior_ui::OpenPart],
        assets: Option<&AssetStore>,
    ) -> Result<Self, String> {
        Self::capture_with(scene, open, assets, false)
    }

    pub(super) fn capture_for_scene_load(
        scene: &ComponentScene,
        assets: Option<&AssetStore>,
    ) -> Result<Self, String> {
        Self::capture_with(scene, &[], assets, true)
    }

    fn capture_with(
        scene: &ComponentScene,
        open: &[crate::behavior_ui::OpenPart],
        assets: Option<&AssetStore>,
        read_only: bool,
    ) -> Result<Self, String> {
        Self::capture_prefabs(scene, open, assets, read_only, BTreeSet::new())
            .map(|prefabs| prefabs.with_clips(scene, assets))
    }

    /// The prefabs `ids`, which no scene has to name, and all they place.
    pub(super) fn capture_named(
        scene: &ComponentScene,
        ids: BTreeSet<String>,
        store: &AssetStore,
    ) -> Result<Self, String> {
        Self::capture_prefabs(scene, &[], Some(store), false, ids)
            .map(|prefabs| prefabs.with_clips(scene, Some(store)))
    }

    /// Forget the prefabs and scenes that `keys` does not name.
    pub(super) fn keep_only(&mut self, keys: &BTreeSet<String>) {
        let key = |file: &String| rot_scene::component_scene::scene_part_key(file);
        self.sources.retain(|id, _| keys.contains(id));
        self.scenes.retain(|file, _| keys.contains(&key(file)));
    }

    /// `prefab` and all it can place, by key in `runtime_prefabs`.
    pub(super) fn placed_from(&self, prefab: &str) -> BTreeSet<String> {
        let mut found = BTreeSet::new();
        let mut pending = vec![prefab];
        while let Some(key) = pending.pop() {
            if found.insert(key.to_owned()) {
                let places = self.places.get(key);
                pending.extend(places.into_iter().flatten().map(String::as_str));
            }
        }
        found
    }

    /// Read the Animation Clips and Timeline files the scene and the
    /// captured prefabs and parts name.
    fn with_clips(mut self, scene: &ComponentScene, assets: Option<&AssetStore>) -> Self {
        let Some(store) = assets else {
            return self;
        };
        let mut ids: BTreeSet<String> = BTreeSet::new();
        let mut sequences: BTreeSet<String> = BTreeSet::new();
        let mut physics: BTreeSet<String> = BTreeSet::new();
        let scenes = std::iter::once(scene)
            .chain(self.sources.values().map(|(_, source)| source.scene()))
            .chain(self.scenes.values().map(|(_, part)| part))
            .chain(self.open.values());
        for document in scenes {
            ids.extend(clip_ids(&document.objects).into_iter().map(str::to_owned));
            sequences.extend(
                sequence_ids(&document.objects)
                    .into_iter()
                    .map(str::to_owned),
            );
            physics.extend(
                physics_material_ids(&document.objects)
                    .into_iter()
                    .map(str::to_owned),
            );
        }
        if !ids.is_empty() {
            let (files, _) = store.read_project_animation_clips();
            for file in files.into_iter().filter(|file| ids.contains(&file.id)) {
                if let Ok(clip) = AnimationClip::read_json(&file.bytes) {
                    self.clips.insert(file.id, (file.hash, clip));
                }
            }
        }
        if !sequences.is_empty() {
            let (files, _) = store.read_project_timeline_files();
            for file in files
                .into_iter()
                .filter(|file| sequences.contains(&file.id))
            {
                if let Ok(sequence) = TimelineSequence::read_json(&file.bytes) {
                    self.sequences.insert(file.id, (file.hash, sequence));
                }
            }
        }
        if !physics.is_empty() {
            let (files, _) = store.read_project_physics_materials();
            for file in files.into_iter().filter(|file| physics.contains(&file.id)) {
                if let Ok(material) = PhysicsMaterial::read_json(&file.bytes) {
                    self.physics_materials
                        .insert(file.id, (file.hash, material));
                }
            }
        }
        self
    }

    fn capture_prefabs(
        scene: &ComponentScene,
        open: &[crate::behavior_ui::OpenPart],
        assets: Option<&AssetStore>,
        read_only: bool,
        named: BTreeSet<String>,
    ) -> Result<Self, String> {
        let open: BTreeMap<String, ComponentScene> = open
            .iter()
            .map(|part| (part.file.clone(), part.scene.as_ref().clone()))
            .collect();
        if named.is_empty()
            && std::iter::once(scene)
                .chain(open.values())
                .all(|scene| references(scene, |_| None).is_empty())
        {
            return Ok(Self {
                open,
                ..Self::default()
            });
        }
        let store = assets.ok_or("Prefab and scene references need the project Assets.")?;
        let mut declarations = Declarations::new(store);
        let top = declarations.references(scene);
        let beside: BTreeMap<&String, Refs> = open
            .iter()
            .map(|(file, part)| (file, declarations.references(part)))
            .collect();
        if named.is_empty() && top.is_empty() && beside.values().all(Refs::is_empty) {
            return Ok(Self {
                open,
                ..Self::default()
            });
        }
        let mut pending = named;
        pending.extend(top.prefabs.iter().cloned());
        let mut pending_scenes = top.scenes.clone();
        for found in beside.values() {
            pending.extend(found.prefabs.iter().cloned());
            pending_scenes.extend(found.scenes.iter().cloned());
        }
        let mut files: Option<BTreeMap<String, PrefabFile>> = None;
        let mut library = PrefabLibrary::default();
        let mut sources = BTreeMap::new();
        let mut inner = BTreeMap::new();
        let mut scenes = BTreeMap::new();
        let mut links: BTreeMap<String, (String, BTreeSet<String>)> = beside
            .into_iter()
            .map(|(file, found)| (file.clone(), (open[file].id.clone(), found.scenes)))
            .collect();
        let mut places = BTreeMap::new();
        let mut warnings = Vec::new();
        let mut project = None;
        loop {
            if read_only && !pending_scenes.is_empty() {
                return Err("A scene-load check does not yet support additive scene parts.".into());
            }
            if let Some(id) = pending.pop_first() {
                if sources.contains_key(&id) {
                    continue;
                }
                let files = files.get_or_insert_with(|| {
                    let (files, _) = if read_only {
                        store.read_existing_project_prefabs()
                    } else {
                        store.read_project_prefabs()
                    };
                    let files: BTreeMap<_, _> = files
                        .into_iter()
                        .map(|file| (file.id.clone(), file))
                        .collect();
                    for file in files.values() {
                        library.insert(file.id.clone(), file.source.clone(), file.bytes.clone());
                    }
                    files
                });
                let file = files
                    .get(&id)
                    .ok_or_else(|| format!("Prefab asset {id:?} is unavailable."))?;
                let resolved = library
                    .resolve(&id)
                    .map_err(|error| format!("Prefab {}: {error}", file.source))?;
                warnings.extend(resolved.warnings.iter().cloned());
                let found = declarations.references(resolved.source.scene());
                places.insert(id.clone(), found.keys());
                pending.extend(found.prefabs);
                pending_scenes.extend(found.scenes);
                for read in resolved.files.iter().filter(|read| **read != id) {
                    inner.insert(read.clone(), files[read].clone());
                }
                sources.insert(id, (file.clone(), resolved.source));
            } else if let Some(file) = pending_scenes.pop_first() {
                // An open scene a script names too is loaded as it is shown.
                if scenes.contains_key(&file) || open.contains_key(&file) {
                    continue;
                }
                if project.is_none() {
                    project = Some(super::project_startup::ProjectDirectory::capture(
                        store.root(),
                    )?);
                }
                let project = project.as_ref().expect("project directory");
                let (part, hash) = project.load_part_scene(&file)?;
                let found = declarations.references(&part);
                let key = rot_scene::component_scene::scene_part_key(&file);
                places.insert(key, found.keys());
                pending.extend(found.prefabs);
                pending_scenes.extend(found.scenes.iter().cloned());
                links.insert(file.clone(), (part.id.clone(), found.scenes));
                scenes.insert(file, (hash, part));
            } else {
                break;
            }
        }
        rot_scene::component_scene::check_scene_part_chains((&scene.id, &top.scenes), &links)
            .map_err(|error| error.to_string())?;
        for file in open.keys() {
            let (id, named) = &links[file];
            rot_scene::component_scene::check_scene_part_chains((id, named), &links)
                .map_err(|error| error.to_string())?;
        }
        for (file, (_, part)) in &scenes {
            // Refuse what a part cannot hold before Play or a build starts.
            rot_scene::component_scene::scene_part_document(file, part.clone())
                .map_err(|error| error.to_string())?;
        }
        Ok(Self {
            root: Some(store.root().into()),
            read_only,
            sources,
            inner,
            scenes,
            open,
            warnings,
            clips: BTreeMap::new(),
            sequences: BTreeMap::new(),
            physics_materials: BTreeMap::new(),
            places,
        })
    }

    pub(super) fn is_empty(&self) -> bool {
        self.sources.is_empty()
            && self.scenes.is_empty()
            && self.open.is_empty()
            && self.clips.is_empty()
            && self.sequences.is_empty()
            && self.physics_materials.is_empty()
    }

    /// Put the captured clips into a runtime copy of a scene. Prefabs and
    /// parts it spawns find theirs there too.
    fn bake_clips(&self, scene: &mut ComponentScene) {
        scene.animation_clips.extend(
            self.clips
                .iter()
                .map(|(id, (_, clip))| (id.clone(), clip.clone())),
        );
        scene.timeline_sequences.extend(
            self.sequences
                .iter()
                .map(|(id, (_, sequence))| (id.clone(), sequence.clone())),
        );
        scene.physics_materials.extend(
            self.physics_materials
                .iter()
                .map(|(id, (_, material))| (id.clone(), *material)),
        );
    }

    pub(super) fn verify(&self) -> Result<(), String> {
        let Some(root) = self.root.as_deref() else {
            return Ok(());
        };
        let verify = if self.read_only {
            rot_assets::verify_project_prefab_read_only
        } else {
            rot_assets::verify_project_prefab
        };
        for file in self.files() {
            verify(root, &file.source, &file.id, &file.bytes)
                .map_err(|error| format!("Prefab {}: {error}", file.source))?;
        }
        if !self.scenes.is_empty() {
            let project = super::project_startup::ProjectDirectory::capture(root)?;
            for (file, (hash, _)) in &self.scenes {
                if project.load_part_scene(file)?.1 != *hash {
                    return Err(format!("Scene {file} changed while preparing to run."));
                }
            }
        }
        Ok(())
    }

    /// Prefab, Animation Clip, Timeline and Physics Material files as
    /// (asset ID, content hash).
    pub(super) fn identities(&self) -> impl Iterator<Item = (&str, &str)> {
        self.files()
            .map(|file| (file.id.as_str(), file.hash.as_str()))
            .chain(
                self.clips
                    .iter()
                    .map(|(id, (hash, _))| (id.as_str(), hash.as_str())),
            )
            .chain(
                self.sequences
                    .iter()
                    .map(|(id, (hash, _))| (id.as_str(), hash.as_str())),
            )
            .chain(
                self.physics_materials
                    .iter()
                    .map(|(id, (hash, _))| (id.as_str(), hash.as_str())),
            )
    }

    /// Missing inner prefabs of the prefabs Scripts spawn.
    pub(super) fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// The scene files baked in as additive parts.
    pub(super) fn scene_parts(&self) -> impl Iterator<Item = &str> {
        self.scenes.keys().map(String::as_str)
    }

    /// Scene parts as (file name, content hash).
    pub(super) fn scene_identities(&self) -> impl Iterator<Item = (&str, &str)> {
        self.scenes
            .iter()
            .map(|(file, (hash, _))| (file.as_str(), hash.as_str()))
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
            .map(|(_, source)| source.scene())
            .chain(self.scenes.values().map(|(_, scene)| scene))
            .chain(self.open.values())
            .flat_map(ComponentScene::script_asset_ids)
    }

    pub(super) fn authored(&self, scene: &ComponentScene) -> Result<ComponentScene, String> {
        let mut scene = scene.clone();
        self.bake_clips(&mut scene);
        for (id, (_, source)) in &self.sources {
            let prefab = RuntimePrefab::new(id, source.scene().clone())
                .map_err(|error| error.to_string())?;
            scene.runtime_prefabs.insert(id.clone(), prefab);
        }
        for (file, (_, part)) in &self.scenes {
            let prefab = rot_scene::component_scene::scene_part(file, part.clone())
                .map_err(|error| error.to_string())?;
            scene
                .runtime_prefabs
                .insert(rot_scene::component_scene::scene_part_key(file), prefab);
        }
        Ok(scene)
    }

    pub(super) fn bake(
        &self,
        scene: &mut ComponentScene,
        files: &BTreeMap<String, ScriptFile>,
    ) -> Result<(), String> {
        self.bake_clips(scene);
        let bake_files = |document: &mut ComponentScene, owner: &str| {
            let scripts = document
                .script_asset_ids()
                .into_iter()
                .map(|script| {
                    files
                        .get(script)
                        .cloned()
                        .map(|file| (script.to_owned(), file))
                        .ok_or_else(|| format!("Lua asset {script} is unavailable in {owner}."))
                })
                .collect::<Result<_, _>>()?;
            document
                .bake_script_assets(scripts)
                .map_err(|error| error.to_string())
        };
        for (id, (file, source)) in &self.sources {
            let mut document = source.scene().clone();
            bake_files(&mut document, &file.source)?;
            let prefab = RuntimePrefab::new(id, document).map_err(|error| error.to_string())?;
            scene.runtime_prefabs.insert(id.clone(), prefab);
        }
        let parts = self.scenes.iter().map(|(file, (_, part))| (file, part));
        for (file, part) in parts.chain(&self.open) {
            let mut document = rot_scene::component_scene::scene_part_document(file, part.clone())
                .map_err(|error| error.to_string())?;
            bake_files(&mut document, file)?;
            let key = rot_scene::component_scene::scene_part_key(file);
            let prefab = RuntimePrefab::new(&key, document).map_err(|error| error.to_string())?;
            scene.runtime_prefabs.insert(key, prefab);
        }
        let key = |file: &String| rot_scene::component_scene::scene_part_key(file);
        // One a World Part names, also a part that is not open, comes and
        // goes with distance, as it is shown.
        let closed = self.scenes.values().map(|(_, part)| part);
        let all = std::iter::once(&*scene).chain(self.open.values());
        let named = all.chain(closed).flat_map(world_part_scenes);
        let named: BTreeSet<String> = named.collect();
        let open = self.open.keys().filter(|file| !named.contains(*file));
        scene.open_parts = open.map(key).collect();
        Ok(())
    }
}

/// The prefab asset IDs and scene file names a scene's Scripts refer to.
#[derive(Default)]
struct Refs {
    prefabs: BTreeSet<String>,
    scenes: BTreeSet<String>,
}

impl Refs {
    fn is_empty(&self) -> bool {
        self.prefabs.is_empty() && self.scenes.is_empty()
    }

    /// Their keys in `runtime_prefabs`.
    fn keys(&self) -> BTreeSet<String> {
        let scenes = self.scenes.iter();
        let scenes = scenes.map(|file| rot_scene::component_scene::scene_part_key(file));
        self.prefabs.iter().cloned().chain(scenes).collect()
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

    fn references(&mut self, scene: &ComponentScene) -> Refs {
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
                        .map(|declared| {
                            declared
                                .fields
                                .into_iter()
                                .filter_map(|(name, value)| {
                                    matches!(
                                        value,
                                        PropertyValue::PrefabRef(_)
                                            | PropertyValue::SceneRef(_)
                                            | PropertyValue::PrefabList(_)
                                            | PropertyValue::SceneList(_)
                                    )
                                    .then_some(name)
                                })
                                .collect()
                        })
                })
                .as_ref()
                .cloned()
        })
    }
}

/// The scene files a scene's World Parts bring.
fn world_part_scenes(scene: &ComponentScene) -> impl Iterator<Item = String> + '_ {
    let parts = scene.objects.iter().flat_map(|object| &object.components);
    parts.filter_map(|component| match &component.kind {
        Component::WorldPart(part) => part.scene.clone(),
        _ => None,
    })
}

fn references(
    scene: &ComponentScene,
    mut declared: impl FnMut(&str) -> Option<BTreeSet<String>>,
) -> Refs {
    let mut refs = Refs::default();
    refs.prefabs
        .extend(rot_scene::breakable::pieces_ids(&scene.objects).map(str::to_owned));
    refs.scenes.extend(world_part_scenes(scene));
    for component in scene.objects.iter().flat_map(|object| &object.components) {
        let Component::Script {
            binding,
            source_kind,
            ..
        } = &component.kind
        else {
            continue;
        };
        let mut values = binding
            .properties
            .iter()
            .filter(|(_, value)| {
                matches!(
                    value,
                    PropertyValue::PrefabRef(Some(_)) | PropertyValue::SceneRef(Some(_))
                ) || matches!(
                    value,
                    PropertyValue::PrefabList(entries) | PropertyValue::SceneList(entries)
                        if entries.iter().any(Option::is_some)
                )
            })
            .peekable();
        if values.peek().is_none() {
            continue;
        }
        let names = source_kind.and_then(|_| declared(&binding.source_id));
        for (name, value) in values {
            if names
                .as_ref()
                .is_some_and(|names| !names.contains(name.as_str()))
            {
                continue;
            }
            match value {
                PropertyValue::PrefabRef(Some(id)) => refs.prefabs.insert(id.clone()),
                PropertyValue::SceneRef(Some(file)) => refs.scenes.insert(file.clone()),
                PropertyValue::PrefabList(entries) => {
                    refs.prefabs.extend(entries.iter().flatten().cloned());
                    true
                }
                PropertyValue::SceneList(entries) => {
                    refs.scenes.extend(entries.iter().flatten().cloned());
                    true
                }
                _ => false,
            };
        }
    }
    refs
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use rot_scene::component_scene::{ComponentSession, ObjectNode, PrefabLibrary, ScriptMovement};
    use rot_scene::{BehaviorBinding, BindingTarget, Scene, Session, Transform};
    use std::fs;
    use std::path::Path;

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

    pub(in crate::scene_editor) const RED: [f32; 4] = [0.9, 0.1, 0.1, 1.];

    /// Write `Assets/Door.prefab` and `Assets/Red Door.prefab`, a Prefab
    /// Variant of it whose root is red, then grow the door's panel on disk,
    /// as an edit made after the variant was saved. Returns the variant's
    /// resolved source as it was before the door changed.
    pub(in crate::scene_editor) fn variant_prefabs(root: &Path) -> (String, PrefabSource) {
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
        let resolved = library.resolve("door").unwrap();
        let variant = PrefabSource::variant("door", &resolved, "red-door", "Red Door").unwrap();
        let mut draft = ComponentSession::prefab_draft(variant);
        let mut red = draft.scene().objects[0].clone();
        let Component::MeshRenderer { tint, .. } = &mut red.components[0].kind else {
            unreachable!()
        };
        *tint = RED;
        draft.put_object(0, red).unwrap();
        let mut variant_bytes = Vec::new();
        draft.scene().write_json(&mut variant_bytes).unwrap();
        rot_assets::publish_project_prefab(
            root,
            "Assets/Red Door.prefab",
            "red-door",
            None,
            Some(&variant_bytes),
        )
        .unwrap();
        library.insert("red-door", "Assets/Red Door.prefab", variant_bytes.into());
        let before = library.resolve("red-door").unwrap();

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

    /// Objects whose first Mesh Renderer is red.
    pub(in crate::scene_editor) fn red_objects(scene: &ComponentScene) -> usize {
        scene
            .objects
            .iter()
            .filter(|object| {
                object.components.iter().any(|component| {
                    matches!(component.kind, Component::MeshRenderer { tint, .. } if tint == RED)
                })
            })
            .count()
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
        let (pinned, spawned) = spawn(root, "house");
        assert_eq!(pinned, BTreeSet::from(["door".into(), "house".into()]));
        assert_eq!(spawned.objects.len(), 4, "spawner, house, door, panel");
        assert_eq!(
            grown_panels(&spawned),
            1,
            "the spawned house holds the current door"
        );
    }

    /// A Prefab Variant spawned by Lua holds its base as it is now, and
    /// keeps its own red.
    #[test]
    fn a_lua_spawn_of_a_prefab_variant_holds_the_current_base() {
        let temporary_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
        fs::create_dir_all(&temporary_root).unwrap();
        let folder = tempfile::Builder::new()
            .prefix("variant-spawn-")
            .tempdir_in(temporary_root.canonicalize().unwrap())
            .unwrap();
        let root = folder.path();
        variant_prefabs(root);
        let (pinned, spawned) = spawn(root, "red-door");
        assert_eq!(pinned, BTreeSet::from(["door".into(), "red-door".into()]));
        assert_eq!(spawned.objects.len(), 3, "spawner, red door, panel");
        assert_eq!(grown_panels(&spawned), 1, "the base's grown panel");
        assert_eq!(red_objects(&spawned), 1, "the variant's red root");
    }

    /// Run one tick of a scene whose script spawns the prefab `asset`.
    /// Returns the prefab files pinned for it and the scene after the tick.
    fn spawn(root: &Path, asset: &str) -> (BTreeSet<String>, ComponentScene) {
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
                            PropertyValue::PrefabRef(Some(asset.into())),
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
        let pinned = prefabs.files().map(|file| file.id.clone()).collect();
        let authored = prefabs.authored(&scene).unwrap();
        assert!(authored.runtime_prefabs[asset].scene().prefabs.is_empty());
        let mut engine = rot_behavior::Engine::new(rot_behavior::Limits::default()).unwrap();
        let mut run = engine.reset_component(&authored, 0).unwrap();
        engine.step(&mut run).unwrap();
        (pinned, run.component_scene().unwrap().clone())
    }

    /// The pieces of a Breakable are carried, and the pieces of its pieces.
    #[test]
    fn a_breakable_s_pieces_and_their_own_pieces_are_carried() {
        let temporary_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
        fs::create_dir_all(&temporary_root).unwrap();
        let folder = tempfile::Builder::new()
            .prefix("breakable-pieces-")
            .tempdir_in(temporary_root.canonicalize().unwrap())
            .unwrap();
        let breaks_into = |id: &str, pieces: &str| {
            let mut scene =
                ComponentScene::from_legacy(&Session::new(Scene::empty("pieces")).unwrap())
                    .unwrap();
            let mut crate_object = object(id, None);
            crate_object
                .components
                .push(rot_scene::component_scene::ComponentInstance {
                    id: format!("{id}-breakable"),
                    enabled: true,
                    kind: Component::Breakable(rot_scene::breakable::Breakable {
                        pieces: Some(pieces.into()),
                        ..Default::default()
                    }),
                });
            scene.objects.push(crate_object);
            scene
        };
        let mut splinter = breaks_into("splinter", "none");
        splinter.objects[0].components.clear();
        for (id, scene) in [
            ("splinter", splinter),
            ("plank", breaks_into("plank", "splinter")),
        ] {
            let bytes = PrefabSource::from_selection(&scene, id)
                .unwrap()
                .bytes()
                .unwrap();
            let path = format!("Assets/{id}.prefab");
            rot_assets::publish_project_prefab(folder.path(), &path, id, None, Some(&bytes))
                .unwrap();
        }
        let store = AssetStore::open(folder.path()).unwrap();
        let scene = breaks_into("crate", "plank");
        let prefabs = ScriptPrefabs::capture(&scene, Some(&store)).unwrap();
        prefabs.verify().unwrap();
        let carried = prefabs.authored(&scene).unwrap().runtime_prefabs;
        assert_eq!(
            carried.keys().map(String::as_str).collect::<Vec<_>>(),
            ["plank", "splinter"]
        );
    }

    #[test]
    fn prefab_and_scene_lists_are_carried_like_single_references() {
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("lists")).unwrap()).unwrap();
        let mut owner = object("owner", None);
        owner
            .components
            .push(rot_scene::component_scene::ComponentInstance {
                id: "spawner".into(),
                enabled: true,
                kind: Component::Script {
                    binding: BehaviorBinding {
                        target: BindingTarget::Object("owner".into()),
                        source_id: "spawner".into(),
                        enabled: true,
                        properties: BTreeMap::from([
                            (
                                "waves".to_owned(),
                                PropertyValue::PrefabList(vec![Some("door".into()), None]),
                            ),
                            (
                                "rooms".to_owned(),
                                PropertyValue::SceneList(vec![
                                    None,
                                    Some("room.scene.json".into()),
                                ]),
                            ),
                            (
                                "boss".to_owned(),
                                PropertyValue::PrefabRef(Some("house".into())),
                            ),
                        ]),
                        state_defaults: BTreeMap::new(),
                        commands: BTreeMap::new(),
                    },
                    source_kind: None,
                    movement: ScriptMovement::Ordinary,
                },
            });
        scene.objects.push(owner);
        let refs = references(&scene, |_| None);
        assert_eq!(
            refs.prefabs.iter().map(String::as_str).collect::<Vec<_>>(),
            ["door", "house"]
        );
        assert_eq!(
            refs.scenes.iter().map(String::as_str).collect::<Vec<_>>(),
            ["room.scene.json"]
        );
    }
}
