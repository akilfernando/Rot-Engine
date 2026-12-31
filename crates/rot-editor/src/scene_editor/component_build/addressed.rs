//! Put the assets with an address in a build: once each, with what they use,
//! in `addressed/` unless a scene of the build has the file already.
use super::payloads::Listed;
use super::*;
use crate::scene_editor::addressed_assets::{PlayAddressed, ProjectAddressed};
use rot_app::creation::{AddressedList, ADDRESSED_DIRECTORY, ADDRESSED_DOCUMENTS, ADDRESSED_LIST};
use rot_app::ResourceRoot;
use rot_assets::AssetKind;

/// The addressed assets of the project with their accepted files.
pub(super) struct AddressedBuild {
    project: ProjectAddressed,
    files: Option<rot_assets::ExportSnapshot>,
    loads: Arc<rot_behavior::addressed::Addressed>,
}

/// Where the scenes of a build have their files, by asset ID, from the root
/// of the build.
#[derive(Default)]
struct InScenes {
    drawn: BTreeMap<String, String>,
    sounds: BTreeMap<String, String>,
    clips: BTreeMap<String, String>,
}

impl InScenes {
    fn read(stage: &Path, folders: &[String]) -> Result<Self, String> {
        let mut found = Self::default();
        for folder in folders {
            let root = ResourceRoot::new(stage.join(folder))?;
            let manifest = CreationManifest::load(&root)?;
            let from_root = |path: String| match folder.as_str() {
                "" => path,
                folder => format!("{folder}/{path}"),
            };
            let add = |to: &mut BTreeMap<String, String>, from: BTreeMap<String, String>| {
                for (id, path) in from {
                    to.entry(id).or_insert_with(|| from_root(path));
                }
            };
            add(&mut found.drawn, manifest.meshes);
            add(&mut found.drawn, manifest.textures);
            add(&mut found.sounds, manifest.sounds.unwrap_or_default());
            add(&mut found.clips, manifest.animations.unwrap_or_default());
        }
        Ok(found)
    }
}

impl AddressedBuild {
    /// `None` when the project has no addresses. One that cannot be loaded
    /// fails an export. In the editor's Play a script is told why.
    pub(super) fn capture(
        store: &AssetStore,
        purpose: project_request::CapturePurpose,
    ) -> Result<Option<Self>, BuildFailure> {
        let unavailable = |error: String| BuildFailureKind::AssetUnavailable.detail(error);
        let Some(project) = ProjectAddressed::capture(store).map_err(unavailable)? else {
            return Ok(None);
        };
        let exports = purpose == project_request::CapturePurpose::Export;
        if exports && !project.problems.is_empty() {
            let problems: Vec<_> = project.problems.values().map(String::as_str).collect();
            return Err(unavailable(problems.join(" ")));
        }
        let ids = project.ids();
        let files = (!ids.is_empty())
            .then(|| store.export_snapshot(&ids))
            .transpose()
            .map_err(|error| unavailable(error.to_string()))?;
        let play = PlayAddressed::of(&project, store).map_err(unavailable)?;
        Ok(Some(Self {
            project,
            files,
            loads: play.assets,
        }))
    }

    /// What a script loads while the build tries a scene out.
    pub(super) fn loads(&self) -> Arc<rot_behavior::addressed::Addressed> {
        Arc::clone(&self.loads)
    }

    /// Every prefab file they were made from.
    pub(super) fn prefabs(&self) -> impl Iterator<Item = &rot_assets::PrefabFile> {
        self.project.prefabs.files()
    }

    /// The scene files that the prefabs' scripts name.
    pub(super) fn scene_parts(&self) -> impl Iterator<Item = &str> {
        self.project.prefabs.scene_parts()
    }

    /// Missing inner prefabs, and what no language can use, one line each.
    pub(super) fn warnings(&self) -> impl Iterator<Item = &String> {
        self.project.warnings()
    }

    /// Write them to `stage`, whose scenes are in `folders`.
    pub(super) fn stage(
        self,
        files: &mut host_build::Staging,
        stage: &Path,
        folders: &[String],
        project_root: &Path,
        shader_values: &[rot_scene::shader_values::ShaderValue],
        cancelled: impl Fn() -> Result<(), PublishError>,
    ) -> Result<(), PublishError> {
        let unavailable =
            |error: String| PublishError::from(BuildFailureKind::AssetUnavailable.detail(error));
        let in_scenes = InScenes::read(stage, folders)?;
        files
            .mkdir(&stage.join(ADDRESSED_DIRECTORY))
            .map_err(|error| error.to_string())?;
        let mut used = rot_behavior::part_assets::AssetFiles::default();
        for asset in &self.project.assets {
            used.extend(&asset.files);
        }
        let mut manifest = CreationManifest {
            format: FORMAT.into(),
            version: VERSION,
            title: ADDRESSED_DIRECTORY.into(),
            game_name: None,
            player: Default::default(),
            input: Default::default(),
            audio: Default::default(),
            physics: Default::default(),
            game_variables: Vec::new(),
            shader_values: Vec::new(),
            scene: ADDRESSED_DOCUMENTS.into(),
            meshes: BTreeMap::new(),
            mesh_normal_policies: BTreeMap::new(),
            textures: BTreeMap::new(),
            texture_roles: Some(self.project.roles.clone()),
            sounds: Some(BTreeMap::new()),
            streamed_sounds: BTreeSet::new(),
            cooked_sounds: BTreeMap::new(),
            animations: Some(BTreeMap::new()),
            tick_millis: None,
            tick_nanos: Some(rot_behavior::DEFAULT_FIXED_TICK.as_nanos() as u64),
            initial_camera: None,
            development: false,
            texture_settings: BTreeMap::new(),
            language_assets: BTreeSet::new(),
            sound_beats: BTreeMap::new(),
            atlas_pages: BTreeMap::new(),
        };
        let mut scripts = BTreeMap::new();
        let mut dependencies = SceneDependencies::default();
        if let Some(assets) = &self.files {
            let listed = Listed {
                meshes: &used.meshes,
                roles: &self.project.roles,
                sounds: &used.sounds,
            };
            let visit = |id: &str, payload: rot_assets::ExportPayload| {
                cancelled().map_err(|_| rot_assets::AssetError("Cancelled".into()))?;
                if let Some(path) = assets.script_path(id) {
                    let rot_assets::ExportPayload::Bytes(bytes) = payload else {
                        return Err(rot_assets::AssetError(format!(
                            "Lua source {path} is a streamed sound."
                        )));
                    };
                    dependencies.source("lua", id, path, &bytes);
                    let text = rot_assets::visual_script::script_text(path, &bytes).map_err(
                        |failure| rot_assets::AssetError(format!("Script {path}: {failure}")),
                    )?;
                    let script = crate::scene_editor::script_assets::source(id, path, text);
                    scripts.insert(id.to_owned(), script);
                    return Ok(());
                }
                let place = match assets.kind(id) {
                    Some(AssetKind::Sound) => in_scenes.sounds.get(id),
                    _ => in_scenes.drawn.get(id),
                };
                let (path, _) = listed.add(&mut manifest, assets, id, &payload, |extension| {
                    let own = || format!("{ADDRESSED_DIRECTORY}/{id}.{extension}");
                    place.cloned().unwrap_or_else(own)
                })?;
                if place.is_none() {
                    files.payload(&stage.join(path), payload)?;
                }
                Ok(())
            };
            let copied = assets.read_verified_build_payloads(&CookCache(project_root), visit);
            cancelled()?;
            copied.map_err(|error| unavailable(error.to_string()))?;
            for (id, bytes) in assets.clips() {
                cancelled()?;
                let path = match in_scenes.clips.get(id) {
                    Some(path) => path.clone(),
                    None => {
                        let path = format!("{ADDRESSED_DIRECTORY}/{id}.json");
                        files
                            .write(stage.join(&path), bytes.as_slice())
                            .map_err(|error| error.to_string())?;
                        path
                    }
                };
                let clips = manifest.animations.as_mut().expect("clip map");
                clips.insert(id.clone(), path);
            }
        }
        self.project.prefabs.verify().map_err(unavailable)?;
        for (id, hash) in self.project.prefabs.identities() {
            dependencies.source("prefab", id, "", hash.as_bytes());
        }
        self.check_scripts(&scripts, &cancelled)?;
        let documents = self.project.documents(&scripts).map_err(unavailable)?;
        check_shaders(&documents, shader_values)?;
        let mut list = AddressedList::new(self.project.assets, self.project.problems, manifest);
        list.languages = self.project.languages;
        let source = serde_json::to_vec(&list.assets).map_err(|error| error.to_string())?;
        let source = <sha2::Sha256 as sha2::Digest>::digest(source).into();
        let identity = dependencies.identity(source, &list.resources)?;
        let documents = rot_scene::cooked_scene::encode(&documents, identity)?;
        files
            .write(stage.join(ADDRESSED_DOCUMENTS), documents)
            .map_err(|error| error.to_string())?;
        cancelled()?;
        let root = ResourceRoot::new(stage)?;
        list.load_documents(&root).map_err(unavailable)?;
        list.check_files(&root).map_err(unavailable)?;
        cancelled()?;
        files
            .write(stage.join(ADDRESSED_LIST), list.to_bytes()?)
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    fn check_scripts(
        &self,
        scripts: &BTreeMap<String, rot_scene::component_scene::ScriptFile>,
        cancelled: &impl Fn() -> Result<(), PublishError>,
    ) -> Result<(), PublishError> {
        if scripts.is_empty() {
            return Ok(());
        }
        let mut engine = rot_behavior::Engine::new(rot_behavior::Limits::default())
            .map_err(|error| error.to_string())?;
        for (id, source) in scripts {
            cancelled()?;
            engine.check_script_file(id, source).map_err(|error| {
                BuildFailureKind::AssetUnavailable
                    .detail(format!("Lua source {}: {error}", source.path))
            })?;
        }
        Ok(())
    }
}

fn check_shaders(
    documents: &rot_scene::component_scene::ComponentScene,
    values: &[rot_scene::shader_values::ShaderValue],
) -> Result<(), BuildFailure> {
    let values = rot_scene::shader_values::ShaderValues::new(values);
    for (id, material) in &documents.materials {
        if let Some(source) = rot_render::resolve_material_shader(material, Some(&values)) {
            rot_render::validate_surface_shader(&source).map_err(|error| {
                BuildFailureKind::BuildFailed.detail(format!("material {id}: {error}"))
            })?;
        }
    }
    Ok(())
}
