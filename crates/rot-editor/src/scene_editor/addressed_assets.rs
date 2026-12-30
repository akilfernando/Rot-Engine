//! What the addresses of a project bring to its game: each addressed asset
//! with the prefabs and files it uses. A build takes them from here.
use super::script_prefab_assets::ScriptPrefabs;
use rot_app::creation::{files_used_by, material_textures, DrawDependencies};
use rot_assets::{AddressKind, AssetStore, TextureRole};
use rot_behavior::addressed::AddressedAsset;
use rot_scene::animation_clip::AnimationClip;
use rot_scene::component_scene::{ComponentScene, RuntimePrefab};
use rot_scene::{MaterialLibrary, Scene, Session};
use std::collections::{BTreeMap, BTreeSet};

/// The addressed assets of a project as its files are now.
pub(super) struct ProjectAddressed {
    pub(super) assets: Vec<AddressedAsset>,
    /// Why an address cannot be loaded, by [`rot_assets::address_key`]. It
    /// takes nothing from the others.
    pub(super) problems: BTreeMap<String, String>,
    pub(super) prefabs: ScriptPrefabs,
    /// Holds the materials and Animation Clips with an address. The prefabs
    /// are baked in with [`Self::documents`].
    own: ComponentScene,
    pub(super) roles: BTreeMap<String, TextureRole>,
}

impl ProjectAddressed {
    /// `None` when no asset of the project has an address.
    pub(super) fn capture(store: &AssetStore) -> Result<Option<Self>, String> {
        let found = store.read_project_addresses();
        if found.assets.is_empty() && found.problems.is_empty() {
            return Ok(None);
        }
        let own = Session::new(Scene::empty("addressed"))
            .and_then(|session| ComponentScene::from_legacy(&session))
            .map_err(|error| error.to_string())?;
        let ids = found.assets.values();
        let ids = ids.filter(|asset| asset.kind == AddressKind::Prefab);
        let ids: BTreeSet<String> = ids.map(|asset| asset.id.clone()).collect();
        let (prefabs, broken) = capture_prefabs(&own, ids, store);
        let placed = prefabs.authored(&own)?.runtime_prefabs;
        let mut this = Self {
            assets: Vec::new(),
            problems: found.problems,
            prefabs,
            own,
            roles: BTreeMap::new(),
        };
        let mut files = DocumentFiles::default();
        for (key, asset) in found.assets {
            let made = match broken.get(&asset.id) {
                Some(problem) => Err(problem.clone()),
                None => this.asset(&asset, &placed, store, &mut files),
            };
            match made {
                Ok(made) => this.assets.push(made),
                Err(problem) => {
                    let problem = format!("{}: {problem}", asset.source);
                    this.problems.insert(key, problem);
                }
            }
        }
        // A broken one stays out, with what only it places.
        let used = this.assets.iter().flat_map(|asset| &asset.prefabs);
        let used = used.cloned().collect();
        this.prefabs.keep_only(&used);
        Ok(Some(this))
    }

    /// `asset` with all it uses. Its documents join `own`.
    fn asset(
        &mut self,
        asset: &rot_assets::AddressedAsset,
        placed: &BTreeMap<String, RuntimePrefab>,
        store: &AssetStore,
        files: &mut DocumentFiles,
    ) -> Result<AddressedAsset, String> {
        let mut made = AddressedAsset::new(asset.address.clone(), asset.kind, asset.id.clone());
        let id = || asset.id.clone();
        let mut roles = BTreeMap::new();
        let mut material = None;
        let mut clip = None;
        match asset.kind {
            AddressKind::Prefab => {
                made.prefabs = self.prefabs.placed_from(&asset.id);
                let mut scene = self.own.clone();
                scene.materials.clear();
                let placed = placed.iter();
                let placed = placed.filter(|(key, _)| made.prefabs.contains(*key));
                scene.runtime_prefabs = placed.map(|(k, p)| (k.clone(), p.clone())).collect();
                for prefab in scene.runtime_prefabs.values() {
                    let mut scripts = prefab.scene().script_asset_ids().into_iter();
                    if let Some(id) = scripts.find(|id| store.ready_script(id).is_none()) {
                        let info = store.asset_info(id);
                        let source = info.map_or(id, |info| info.source.as_str());
                        return Err(format!("{source} is not ready. Repair it in Assets."));
                    }
                }
                made.files = files_used_by(&scene)?;
                // A missing level of detail is left out, as in a scene.
                let drawn = DrawDependencies::from_components(&scene)?;
                let missing = |id: &String| store.mesh(id).is_none();
                let levels = drawn.lod_meshes.iter().filter(|id| missing(id));
                levels.for_each(|id| {
                    made.files.meshes.remove(id);
                });
                roles = drawn.texture_roles;
            }
            AddressKind::Mesh => made.files.meshes = BTreeSet::from([id()]),
            AddressKind::Sound => made.files.sounds = BTreeSet::from([id()]),
            AddressKind::Texture => made.files.textures = BTreeSet::from([id()]),
            AddressKind::Material => {
                let found = files.material(store, &asset.id)?;
                let textures = material_textures(&found);
                roles.extend(textures.map(|(id, role)| (id.clone(), role)));
                made.files.textures = roles.keys().cloned().collect();
                material = Some(found);
            }
            AddressKind::Clip => clip = Some(files.clip(store, &asset.id)?),
        }
        for id in made.files.ids() {
            let source = || {
                let info = store.asset_info(id);
                info.map_or(id.as_str(), |info| info.source.as_str())
            };
            let ready = store.export_snapshot(&BTreeSet::from([id.clone()]));
            let ready =
                ready.map_err(|_| format!("{} is not ready. Repair it in Assets.", source()))?;
            let Some(has) = ready.texture_role(id) else {
                continue;
            };
            if *roles.entry(id.clone()).or_insert(has) != has {
                return Err(format!("{} has the wrong Texture Role.", source()));
            }
        }
        self.roles.extend(roles);
        self.own
            .materials
            .extend(material.map(|found| (id(), found)));
        self.own
            .animation_clips
            .extend(clip.map(|found| (id(), found)));
        Ok(made)
    }

    /// The scene that holds every document, with the prefabs' scripts from
    /// `scripts` by asset ID.
    pub(super) fn documents(
        &self,
        scripts: &BTreeMap<String, rot_scene::component_scene::ScriptFile>,
    ) -> Result<ComponentScene, String> {
        let mut scene = self.own.clone();
        self.prefabs.bake(&mut scene, scripts)?;
        Ok(scene)
    }

    /// Every file and script the assets need, by asset ID.
    pub(super) fn ids(&self) -> BTreeSet<String> {
        let files = self.assets.iter().flat_map(|asset| asset.files.ids());
        let scripts = self.prefabs.scripts().map(str::to_owned);
        files.cloned().chain(scripts).collect()
    }
}

/// The prefabs `ids` and all they place. One that cannot be read is told by
/// its ID and leaves the others as they are.
fn capture_prefabs(
    scene: &ComponentScene,
    ids: BTreeSet<String>,
    store: &AssetStore,
) -> (ScriptPrefabs, BTreeMap<String, String>) {
    if ids.is_empty() {
        return Default::default();
    }
    let capture = |ids: BTreeSet<String>| {
        let prefabs = ScriptPrefabs::capture_named(scene, ids, store)?;
        prefabs.authored(scene)?;
        Ok::<_, String>(prefabs)
    };
    if let Ok(prefabs) = capture(ids.clone()) {
        return (prefabs, BTreeMap::new());
    }
    let mut good = BTreeSet::new();
    let mut broken = BTreeMap::new();
    for id in ids {
        match capture(BTreeSet::from([id.clone()])) {
            Ok(_) => {
                good.insert(id);
            }
            Err(problem) => {
                broken.insert(id, problem);
            }
        }
    }
    match capture(good.clone()) {
        Ok(prefabs) => (prefabs, broken),
        Err(problem) => {
            broken.extend(good.into_iter().map(|id| (id, problem.clone())));
            (ScriptPrefabs::default(), broken)
        }
    }
}

/// Files read once, when the first address needs them.
#[derive(Default)]
struct DocumentFiles {
    materials: Option<MaterialLibrary>,
    clips: Option<BTreeMap<String, AnimationClip>>,
}

impl DocumentFiles {
    fn material(
        &mut self,
        store: &AssetStore,
        id: &str,
    ) -> Result<rot_scene::OpaqueMaterial, String> {
        let library = self.materials.get_or_insert_with(|| {
            let mut library = MaterialLibrary::default();
            for file in store.read_project_materials().0 {
                library.insert(&file.id, &file.source, &file.bytes, Some(&file.hash));
            }
            library
        });
        let resolved = library.resolve(id).map_err(|error| error.to_string())?;
        Ok(resolved.material)
    }

    fn clip(&mut self, store: &AssetStore, id: &str) -> Result<AnimationClip, String> {
        let clips = self.clips.get_or_insert_with(|| {
            let files = store.read_project_animation_clips().0.into_iter();
            files
                .filter_map(|file| Some((file.id, AnimationClip::read_json(&file.bytes).ok()?)))
                .collect()
        });
        let clip = clips.get(id).cloned();
        clip.ok_or_else(|| "The Animation Clip cannot be read.".to_owned())
    }
}
