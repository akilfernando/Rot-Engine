//! A small read-only launch descriptor for exported creator content.
//! The supported scene document owns authored state; this is not a second project editor.
use crate::{MeshMap, ResourceRoot, TextureMap};
use rot_assets::TextureRole;
use rot_scene::{
    audio_mixer::AudioMixerSettings,
    component_scene::{self, Component, ComponentScene, Geometry},
    OpaqueMaterial, Scene, SceneError, Session, SoundAssetReferences,
};
use serde::{de, Deserialize, Deserializer, Serialize};
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{self, BufReader, Cursor, Read, Seek},
    path::Path,
    sync::Arc,
    time::Duration,
};

mod addressed_files;
#[cfg(test)]
mod asset_needs_tests;
mod catalog;
mod clips;
pub mod component_play_check;
mod part_files;
pub use addressed_files::{
    AddressedGame, AddressedList, ADDRESSED_DIRECTORY, ADDRESSED_DOCUMENTS, ADDRESSED_LIST,
};
pub use catalog::{BuildScene, SceneCatalog, SCENE_CATALOG_NAME};
pub use clips::{ClipCost, LoadedClips};
pub use part_files::{PartFiles, PartMedia};

pub const DESCRIPTOR_NAME: &str = "app.json";
pub const FORMAT: &str = "rot-application";
pub const NO_AUDIO_VERSION: u32 = 5;
/// The audio-capable descriptor without imported transform animation.
pub const NO_ANIMATION_VERSION: u32 = 6;
pub const VERSION: u32 = 7;
pub const MAX_DESCRIPTOR_BYTES: usize = 8 * 1024 * 1024;
/// Where a build keeps what only other languages use, beside `assets`.
pub const LANGUAGE_ASSETS_DIRECTORY: &str = "assets/languages";
pub const STARTUP_TRANSITION_NAME: &str = "startup-transition.json";
pub const STARTUP_TARGET_DIRECTORY: &str = "transition";
const STARTUP_TARGET_MANIFEST: &str = "transition/app.json";
const STARTUP_TRANSITION_BYTES: usize = 4096;

/// Optional once-per-launch metadata for the single packaged Start Button edge.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StartupTransition {
    version: u32,
    pub source_scene_id: String,
    pub action_id: String,
    pub target_scene_id: String,
    target_manifest: String,
}

impl StartupTransition {
    pub fn new(source_scene_id: String, action_id: String, target_scene_id: String) -> Self {
        Self {
            version: 1,
            source_scene_id,
            action_id,
            target_scene_id,
            target_manifest: STARTUP_TARGET_MANIFEST.into(),
        }
    }

    pub fn load(root: &ResourceRoot, source: &RuntimeScene) -> Result<Option<Self>, String> {
        let Some(bytes) = root.read_optional(STARTUP_TRANSITION_NAME, STARTUP_TRANSITION_BYTES)?
        else {
            return Ok(None);
        };
        let route: Self = serde_json::from_slice(&bytes)
            .map_err(|error| format!("Invalid {STARTUP_TRANSITION_NAME}: {error}"))?;
        route.validate()?;
        let scene = source.scene();
        if scene.id != route.source_scene_id {
            return Err("Start Transition source scene ID differs from the startup scene".into());
        }
        if !scene.actions.get(&route.action_id).is_some_and(|action| {
            matches!(action.kind, rot_scene::input::ActionKind::Button { .. })
        }) {
            return Err(format!(
                "Start Button {:?} is missing or is not a Button in the startup scene",
                route.action_id
            ));
        }
        Ok(Some(route))
    }

    pub fn load_destination(
        &self,
        root: &ResourceRoot,
    ) -> Result<(ResourceRoot, CreationManifest, RuntimeScene), String> {
        self.validate()?;
        let child = root.resolve(STARTUP_TARGET_DIRECTORY)?;
        let path = root.resolve(&self.target_manifest)?;
        if path.parent() != Some(child.as_path()) {
            return Err("Start Transition manifest escapes its scene resource directory".into());
        }
        let resources = ResourceRoot::new(child)?;
        let manifest = CreationManifest::load(&resources)?;
        let snapshot = manifest.load_snapshot(&resources)?;
        let SceneSnapshot::Components(target) = snapshot else {
            return Err("Start Transition requires a packaged component scene".into());
        };
        if target.id != self.target_scene_id {
            return Err(
                "Start Transition destination scene ID differs from its configured ID".into(),
            );
        }
        let scene = manifest.runtime_scene(SceneSnapshot::Components(target))?;
        let dependencies = scene.draw_dependencies()?;
        if !dependencies.matches_meshes(&manifest.meshes)
            || manifest.texture_roles.is_none()
            || !manifest
                .scene_textures()
                .eq((dependencies.texture_roles.iter())
                    .filter(|(id, _)| !manifest.only_packed(&dependencies, id)))
        {
            return Err(
                "Start Transition resources differ from the destination scene dependencies".into(),
            );
        }
        Ok((resources, manifest, scene))
    }

    fn validate(&self) -> Result<(), String> {
        if self.version != 1 || self.target_manifest != STARTUP_TARGET_MANIFEST {
            return Err("Unsupported Start Transition descriptor or destination manifest".into());
        }
        for id in [
            &self.source_scene_id,
            &self.action_id,
            &self.target_scene_id,
        ] {
            rot_scene::validate_id(id).map_err(|error| error.to_string())?;
        }
        if self.source_scene_id == self.target_scene_id {
            return Err("Start Transition destination must be a different scene".into());
        }
        Ok(())
    }
}

/// Launch data for an application unified natively on `ComponentScene`.
pub struct RuntimeScene {
    scene: Box<ComponentScene>,
    loaded_legacy_version: Option<u32>,
}

enum SceneSnapshot {
    Legacy(Box<Session>),
    Components(Box<ComponentScene>),
}

impl SceneSnapshot {
    fn from_bytes(bytes: &[u8]) -> Result<Self, SceneError> {
        if bytes.len() as u64 > rot_scene::MAX_FILE_BYTES {
            return Self::read_large(Cursor::new(bytes));
        }
        match Session::from_snapshot_bytes(bytes) {
            Ok(session) => Ok(Self::Legacy(Box::new(session))),
            Err(SceneError::UnsupportedVersion(version))
                if version == u64::from(component_scene::FORMAT_VERSION) =>
            {
                ComponentScene::read_json(bytes)
                    .map(Box::new)
                    .map(Self::Components)
            }
            Err(error) => Err(error),
        }
    }

    fn from_file(mut file: File) -> Result<Self, SceneError> {
        if file.metadata()?.len() <= rot_scene::MAX_FILE_BYTES {
            let mut bytes = Vec::new();
            (&mut file)
                .take(rot_scene::MAX_FILE_BYTES + 1)
                .read_to_end(&mut bytes)?;
            if bytes.len() as u64 <= rot_scene::MAX_FILE_BYTES {
                return Self::from_bytes(&bytes);
            }
            file.rewind()?;
        }
        Self::read_large(file)
    }

    fn read_large(mut input: impl Read + Seek) -> Result<Self, SceneError> {
        match probe_large_scene(BufReader::new(&mut input))? {
            OversizedFormat::Legacy => Err(SceneError::Invalid("file exceeds 1 MiB".into())),
            OversizedFormat::Future(version) => Err(SceneError::UnsupportedVersion(version)),
            OversizedFormat::Components => {
                input.rewind()?;
                // The strict decoder checks every field and duplicate. A
                // failed component decode never retries as legacy.
                ComponentScene::read_json(input)
                    .map(Box::new)
                    .map(Self::Components)
            }
        }
    }
}

#[derive(Clone, Copy)]
enum OversizedFormat {
    Legacy,
    Future(u64),
    Components,
}

fn probe_large_scene(source: impl Read) -> Result<OversizedFormat, SceneError> {
    let token_budget = Cell::new(Some(0));
    let decision = Cell::new(None);
    let mut parser = serde_json::Deserializer::from_reader(ProbeReader {
        source,
        token_budget: &token_budget,
        decision: &decision,
    });
    let result = parser.deserialize_map(OversizedEnvelope {
        token_budget: &token_budget,
        decision: &decision,
    });
    if let Some(decision) = decision.get() {
        return Ok(decision);
    }
    result?;
    Err(SceneError::Invalid("expected a rot-scene document".into()))
}

struct OversizedEnvelope<'a> {
    token_budget: &'a Cell<Option<usize>>,
    decision: &'a Cell<Option<OversizedFormat>>,
}

impl<'de> de::Visitor<'de> for OversizedEnvelope<'_> {
    type Value = ();

    fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("a rot-scene envelope")
    }

    fn visit_map<M: de::MapAccess<'de>>(self, mut fields: M) -> Result<(), M::Error> {
        use serde::de::Error;

        let mut known_format = false;
        let mut known_version = false;
        loop {
            self.token_budget.set(Some(0));
            let field = fields.next_key::<String>()?;
            self.token_budget.set(None);
            match field.as_deref() {
                Some("format") => {
                    self.token_budget.set(Some(0));
                    let format = fields.next_value::<String>()?;
                    self.token_budget.set(None);
                    if format != "rot-scene" || known_format {
                        return Err(M::Error::custom("invalid rot-scene format"));
                    }
                    known_format = true;
                }
                Some("format_version") => {
                    if known_version {
                        return Err(M::Error::duplicate_field("format_version"));
                    }
                    self.token_budget.set(Some(0));
                    let version = fields.next_value::<u64>()?;
                    self.token_budget.set(None);
                    match version.cmp(&u64::from(component_scene::FORMAT_VERSION)) {
                        std::cmp::Ordering::Less => {
                            self.decision.set(Some(OversizedFormat::Legacy))
                        }
                        std::cmp::Ordering::Greater => {
                            self.decision.set(Some(OversizedFormat::Future(version)))
                        }
                        std::cmp::Ordering::Equal => known_version = true,
                    }
                }
                Some(_) => {
                    fields.next_value::<de::IgnoredAny>()?;
                }
                None => return Err(M::Error::custom("missing rot-scene format or version")),
            }
            if known_format && known_version {
                self.decision.set(Some(OversizedFormat::Components));
            }
            if self.decision.get().is_some() {
                // Stop serde before it reads any remaining fields. For a
                // v23 candidate the authoritative parse will read them.
                return Err(M::Error::custom("scene format identified"));
            }
        }
    }
}

struct ProbeReader<'a, R> {
    source: R,
    token_budget: &'a Cell<Option<usize>>,
    decision: &'a Cell<Option<OversizedFormat>>,
}

impl<R: Read> Read for ProbeReader<'_, R> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        if self.decision.get().is_some() {
            return Ok(0);
        }
        let Some(consumed) = self.token_budget.get() else {
            return self.source.read(bytes);
        };
        // Enough for the longest envelope key written as Unicode escapes.
        if consumed == 128 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "oversized scene envelope token",
            ));
        }
        let len = bytes.len().min(1);
        let read = self.source.read(&mut bytes[..len])?;
        if read == 1
            && (consumed != 0 || !matches!(bytes[0], b' ' | b'\r' | b'\n' | b'\t' | b':' | b','))
        {
            self.token_budget.set(Some(consumed + 1));
        }
        Ok(read)
    }
}

impl RuntimeScene {
    pub fn from_snapshot(bytes: &[u8]) -> Result<Self, String> {
        Self::from_document(SceneSnapshot::from_bytes(bytes).map_err(snapshot_error)?)
    }

    fn from_document(snapshot: SceneSnapshot) -> Result<Self, String> {
        match snapshot {
            SceneSnapshot::Legacy(session) => {
                let loaded_legacy_version = Some(session.loaded_format_version());
                let scene = Box::new(
                    ComponentScene::from_legacy(&session).map_err(|error| error.to_string())?,
                );
                Ok(Self {
                    scene,
                    loaded_legacy_version,
                })
            }
            SceneSnapshot::Components(scene) => Self::from_components(scene),
        }
    }

    pub fn from_components(scene: Box<ComponentScene>) -> Result<Self, String> {
        Self::from_components_checked(scene).map_err(|error| error.to_string())
    }

    /// The Hierarchy's folders end here: a running game has none.
    pub fn from_components_checked(mut scene: Box<ComponentScene>) -> Result<Self, SceneError> {
        scene.validate()?;
        scene.folders = Default::default();
        Ok(Self {
            scene,
            loaded_legacy_version: None,
        })
    }

    pub fn scene(&self) -> &ComponentScene {
        &self.scene
    }

    pub fn into_scene(self) -> Box<ComponentScene> {
        self.scene
    }

    pub fn draw_dependencies(&self) -> Result<DrawDependencies, String> {
        DrawDependencies::from_components(&self.scene)
    }

    pub fn sound_asset_references(&self) -> SoundAssetReferences {
        self.scene.sound_asset_references()
    }

    pub fn active_animation_clip_ids(&self) -> Result<BTreeSet<String>, String> {
        let hierarchy = self.scene.validate().map_err(|error| error.to_string())?;
        Ok(self
            .scene
            .active_animation_clip_ids(&hierarchy)
            .into_iter()
            .chain(
                self.scene
                    .runtime_prefabs
                    .values()
                    .flat_map(|prefab| prefab.scene().all_animation_clip_ids()),
            )
            .map(str::to_owned)
            .collect())
    }

    pub fn has_player_camera(&self) -> bool {
        self.scene
            .validate()
            .is_ok_and(|hierarchy| self.scene.effective_camera(&hierarchy).is_some())
    }
}

fn snapshot_error(error: SceneError) -> String {
    match error {
        SceneError::UnsupportedVersion(version) => format!(
            "unsupported scene version {version}. The player supports versions 1 through {}.",
            component_scene::FORMAT_VERSION
        ),
        error => error.to_string(),
    }
}

/// Mesh and texture dependencies, including objects that start disabled.
pub struct DrawDependencies {
    pub meshes: BTreeSet<String>,
    /// Alternates may be unavailable. Only accepted alternates are packaged.
    pub lod_meshes: BTreeSet<String>,
    pub texture_roles: BTreeMap<String, TextureRole>,
    /// The textures that Sprite Renderers and Tilemaps draw.
    pub sprite_textures: BTreeSet<String>,
    /// Those of them that something else reads too, so a build must hold
    /// the picture itself.
    pub shared_textures: BTreeSet<String>,
}

impl DrawDependencies {
    pub fn from_scene(scene: &Scene) -> Result<Self, String> {
        let meshes = scene
            .objects
            .iter()
            .filter_map(|object| object.mesh.clone());
        let materials = scene
            .objects
            .iter()
            .filter_map(|object| object.material.as_ref())
            .filter_map(|id| scene.materials.get(id));
        Self::collect(meshes, materials)
    }

    pub fn from_components(scene: &ComponentScene) -> Result<Self, String> {
        let prefabs = scene.runtime_prefabs.values().map(|prefab| prefab.scene());
        let script_materials = rot_scene::material_script::script_materials(scene);
        Self::from_documents(scene, &prefabs.collect::<Vec<_>>(), script_materials)
    }

    /// What the objects of a running scene use, without the prefabs and
    /// scenes that wait to be placed in it.
    pub fn from_running(scene: &ComponentScene) -> Result<Self, String> {
        Self::from_documents(scene, &[], Vec::new())
    }

    fn from_documents(
        scene: &ComponentScene,
        prefabs: &[&ComponentScene],
        script_materials: Vec<&OpaqueMaterial>,
    ) -> Result<Self, String> {
        let documents = || std::iter::once(scene).chain(prefabs.iter().copied());
        let renderers = || {
            documents().flat_map(|scene| {
                scene
                    .objects
                    .iter()
                    .flat_map(|object| &object.components)
                    .filter_map(move |component| {
                        let (geometry, material, lod_levels) = component.kind.render_geometry()?;
                        Some((scene, geometry, material, lod_levels))
                    })
            })
        };
        let imported = |geometry: &Geometry| match geometry {
            Geometry::Imported { asset } => Some(asset.clone()),
            _ => None,
        };
        let rigs = documents()
            .flat_map(|scene| scene.objects.iter())
            .flat_map(|object| &object.components)
            .filter_map(|component| match &component.kind {
                Component::SpriteRenderer(sprite) => sprite.rig.clone(),
                _ => None,
            });
        let meshes = renderers()
            .filter_map(|(_, geometry, _, _)| imported(geometry))
            .chain(rigs);
        let materials = renderers()
            .filter_map(|(scene, _, material, _)| {
                material.as_ref().and_then(|id| scene.materials.get(id))
            })
            .chain(script_materials);
        let mut dependencies = Self::collect(meshes, materials)?;
        let mut shared: BTreeSet<String> = dependencies.texture_roles.keys().cloned().collect();
        dependencies.lod_meshes = renderers()
            .flat_map(|(_, _, _, lods)| lods.iter().filter_map(|level| imported(&level.geometry)))
            .filter(|id| !dependencies.meshes.contains(id))
            .collect();
        if dependencies
            .texture_roles
            .keys()
            .any(|id| dependencies.lod_meshes.contains(id))
        {
            return Err("Mesh LOD and texture asset IDs must be distinct before export.".into());
        }
        for (id, component_name) in documents()
            .flat_map(|scene| scene.objects.iter())
            .flat_map(|object| &object.components)
            .filter_map(|component| match &component.kind {
                Component::ReflectionProbe(probe) => {
                    probe.panorama.as_ref().map(|id| (id, "Reflection Probe"))
                }
                Component::LightProbeVolume(volume) => volume
                    .baked
                    .as_ref()
                    .map(|baked| (&baked.texture, "Light Probe Volume")),
                Component::UiImage(image) => image.texture.as_ref().map(|id| (id, "UI")),
                Component::ParticleSystem(system) => {
                    system.texture.as_ref().map(|id| (id, "Particle System"))
                }
                Component::LineRenderer(line) => {
                    line.texture.as_ref().map(|id| (id, "Line Renderer"))
                }
                Component::TrailRenderer(trail) => {
                    trail.texture.as_ref().map(|id| (id, "Trail Renderer"))
                }
                Component::SpriteRenderer(sprite) => {
                    sprite.texture.as_ref().map(|id| (id, "Sprite Renderer"))
                }
                Component::Tilemap(tilemap) => tilemap.texture.as_ref().map(|id| (id, "Tilemap")),
                Component::Decal(decal) => decal.texture.as_ref().map(|id| (id, "Decal")),
                Component::Light {
                    cookie: Some(cookie),
                    ..
                } => Some((&cookie.texture, "Light cookie")),
                _ => None,
            })
            .chain(
                documents()
                    .flat_map(|scene| scene.objects.iter())
                    .flat_map(|object| &object.components)
                    .filter_map(|component| match &component.kind {
                        Component::LensFlare(flare) => Some(flare),
                        _ => None,
                    })
                    .flat_map(|flare| flare.textures())
                    .map(|id| (id, "Lens Flare")),
            )
            .chain(scene.sky_image.iter().map(|image| (&image.texture, "Sky")))
            .chain(
                scene
                    .baked_lighting
                    .iter()
                    .map(|baked| (&baked.texture, "Baked lighting")),
            )
        {
            if matches!(component_name, "Sprite Renderer" | "Tilemap") {
                dependencies.sprite_textures.insert(id.clone());
            } else {
                shared.insert(id.clone());
            }
            if dependencies.meshes.contains(id)
                || dependencies.lod_meshes.contains(id)
                || dependencies
                    .texture_roles
                    .insert(id.clone(), TextureRole::BaseColor)
                    .is_some_and(|role| role != TextureRole::BaseColor)
            {
                return Err(format!(
                    "{component_name} texture {id} requires the Base Color import role."
                ));
            }
        }
        // A lookup table and a decal's Normal Map are read as stored, so
        // they are packaged as Linear data.
        for (id, use_name) in scene
            .post_process
            .as_ref()
            .and_then(|post| post.color_lookup.texture.as_ref())
            .map(|id| (id, "Lookup table"))
            .into_iter()
            .chain(
                documents()
                    .flat_map(|scene| scene.objects.iter())
                    .flat_map(|object| &object.components)
                    .filter_map(|component| match &component.kind {
                        Component::Decal(decal) => decal
                            .normal_texture
                            .as_ref()
                            .map(|id| (id, "Decal Normal Map")),
                        _ => None,
                    }),
            )
        {
            if dependencies.meshes.contains(id)
                || dependencies.lod_meshes.contains(id)
                || dependencies
                    .texture_roles
                    .insert(id.clone(), TextureRole::Data)
                    .is_some_and(|role| role != TextureRole::Data)
            {
                return Err(format!(
                    "{use_name} texture {id} requires the Linear data import role."
                ));
            }
        }
        shared.retain(|id| dependencies.sprite_textures.contains(id));
        dependencies.shared_textures = shared;
        Ok(dependencies)
    }

    pub fn include_available_lods(&mut self, store: Option<&rot_assets::AssetStore>) {
        if let Some(store) = store {
            self.meshes.extend(
                self.lod_meshes
                    .iter()
                    .filter(|id| store.mesh(id).is_some())
                    .cloned(),
            );
        }
    }

    fn matches_meshes(&self, packaged: &BTreeMap<String, String>) -> bool {
        self.meshes.iter().all(|id| packaged.contains_key(id))
            && packaged
                .keys()
                .all(|id| self.meshes.contains(id) || self.lod_meshes.contains(id))
    }

    fn collect<'a>(
        meshes: impl Iterator<Item = String>,
        materials: impl Iterator<Item = &'a OpaqueMaterial>,
    ) -> Result<Self, String> {
        let meshes: BTreeSet<_> = meshes.collect();
        let texture_roles = texture_roles(materials)?;
        if texture_roles.keys().any(|id| meshes.contains(id)) {
            return Err("Mesh and texture asset IDs must be distinct before export.".into());
        }
        Ok(Self {
            meshes,
            lod_meshes: BTreeSet::new(),
            texture_roles,
            sprite_textures: BTreeSet::new(),
            shared_textures: BTreeSet::new(),
        })
    }
}

/// Every texture asset a material names, with the role it is read in.
/// Inactive asset slots are still launch dependencies. Named render
/// textures are produced by the scene and have no packaged payload.
pub fn material_textures(
    material: &OpaqueMaterial,
) -> impl Iterator<Item = (&String, TextureRole)> {
    [
        (&material.base_color_texture, TextureRole::BaseColor),
        (&material.roughness_texture, TextureRole::Roughness),
        (&material.metallic_texture, TextureRole::Metallic),
        (&material.normal_texture, TextureRole::Normal),
        (&material.emissive_texture, TextureRole::Emissive),
        (&material.occlusion_texture, TextureRole::Occlusion),
        (&material.height_texture, TextureRole::Data),
        (&material.coat_texture, TextureRole::Data),
        (&material.coat_roughness_texture, TextureRole::Data),
    ]
    .into_iter()
    .filter_map(|(id, role)| id.as_ref().map(|id| (id, role)))
    .chain(
        material
            .terrain_layers
            .iter()
            .map(|id| (id, TextureRole::BaseColor)),
    )
    .chain(
        material
            .terrain_layer_normals
            .iter()
            .flatten()
            .map(|id| (id, TextureRole::Normal)),
    )
    .chain(material.shader_textures.iter().filter_map(|slot| {
        slot.texture
            .as_ref()
            .map(|id| (id, shader_texture_role(slot)))
    }))
}

/// A shader texture imports as Linear data or as Base Color.
pub fn shader_texture_role(slot: &rot_scene::ShaderTexture) -> TextureRole {
    if slot.linear {
        TextureRole::Data
    } else {
        TextureRole::BaseColor
    }
}

/// How a message names a texture role.
pub fn texture_role_name(role: TextureRole) -> &'static str {
    match role {
        TextureRole::BaseColor => "Base Color",
        TextureRole::Roughness => "Roughness",
        TextureRole::Metallic => "Metallic",
        TextureRole::Normal => "Normal",
        TextureRole::Emissive => "Emissive",
        TextureRole::Occlusion => "Occlusion",
        TextureRole::Data => "Linear data",
    }
}

pub fn texture_roles<'a>(
    materials: impl Iterator<Item = &'a OpaqueMaterial>,
) -> Result<BTreeMap<String, TextureRole>, String> {
    let mut roles = BTreeMap::new();
    for material in materials {
        for (id, role) in material_textures(material) {
            if let Some(old) = roles.insert(id.clone(), role).filter(|&old| old != role) {
                return Err(format!(
                    "Texture {id} is used as {} and as {}; one texture cannot serve two roles. Import a second copy for the other use.",
                    texture_role_name(old),
                    texture_role_name(role)
                ));
            }
        }
    }
    Ok(roles)
}

/// Explicit launch framing. Navigation remains interactive after initialization.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InitialCamera {
    pub target: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub orthographic: bool,
}

impl InitialCamera {
    pub fn camera_state(self) -> Result<rot_render::CameraState, String> {
        let state = rot_render::CameraState {
            target: self.target,
            yaw: self.yaw,
            pitch: self.pitch,
            distance: self.distance,
            orthographic: self.orthographic,
        };
        state
            .is_valid()
            .then_some(state)
            .ok_or_else(|| "Invalid application initial_camera".into())
    }
}

pub const DEFAULT_WINDOW_SIZE: PlayerWindowSize = PlayerWindowSize {
    width: 1100,
    height: 760,
};
pub const MIN_WINDOW_SIZE: PlayerWindowSize = PlayerWindowSize {
    width: 800,
    height: 540,
};
pub const MAX_WINDOW_SIZE: PlayerWindowSize = PlayerWindowSize {
    width: 3840,
    height: 2160,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlayerWindowSize {
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlayerWindowMode {
    #[default]
    Windowed,
    BorderlessFullscreen,
}

impl PlayerWindowMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Windowed => "Windowed",
            Self::BorderlessFullscreen => "Borderless Fullscreen",
        }
    }
}

pub use rot_scene::quality::PlayerQuality;

pub const PACKAGED_PLAYER_ICON: &str = "player-icon.png";
const MAX_ICON_BYTES: usize = 2 * 1024 * 1024;
const MAX_ICON_EDGE: u32 = 512;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlayerWindow {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_player_value"
    )]
    pub title: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_player_value"
    )]
    pub initial_size: Option<PlayerWindowSize>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_player_value"
    )]
    pub mode: Option<PlayerWindowMode>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_player_value"
    )]
    pub product_version: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_player_value"
    )]
    pub icon: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_player_value"
    )]
    pub quality: Option<PlayerQuality>,
    /// The fraction of the window the 3D scene renders at.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_player_value"
    )]
    pub render_scale: Option<rot_scene::quality::RenderScale>,
    /// The project's edits to the Low, Medium and High levels.
    #[serde(
        default,
        skip_serializing_if = "rot_scene::quality::QualityLevels::is_default"
    )]
    pub quality_levels: rot_scene::quality::QualityLevels,
    /// The default and fallback languages (Project Settings → Localization).
    #[serde(
        default,
        skip_serializing_if = "rot_scene::localization::LocalizationSettings::is_default"
    )]
    pub localization: rot_scene::localization::LocalizationSettings,
    /// The size in pixels a pixel art game is drawn at, shown at the largest
    /// whole-number multiple that fits the window. None draws at the
    /// window's own size.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_player_value"
    )]
    pub pixel_size: Option<PlayerWindowSize>,
    /// The project's Save Version and edited save check.
    #[serde(
        default,
        skip_serializing_if = "rot_support::save_data::SaveSettings::is_default"
    )]
    pub saves: rot_support::save_data::SaveSettings,
}

/// The smallest and largest Pixel Size edges, in pixels.
pub const MIN_PIXEL_SIZE: PlayerWindowSize = PlayerWindowSize {
    width: 16,
    height: 16,
};
pub const MAX_PIXEL_SIZE: PlayerWindowSize = MAX_WINDOW_SIZE;

fn present_player_value<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

fn validate_title(title: &str) -> Result<(), String> {
    if title.is_empty()
        || title.trim() != title
        || title.len() > 128
        || title.chars().any(char::is_control)
    {
        return Err("Application title must be 1–128 UTF-8 bytes without controls or surrounding whitespace".into());
    }
    Ok(())
}

impl PlayerWindow {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn validate(&self) -> Result<(), String> {
        if let Some(title) = &self.title {
            validate_title(title)?;
        }
        if let Some(version) = &self.product_version {
            if version.is_empty()
                || version.trim() != version
                || version.len() > 64
                || version.chars().any(char::is_control)
            {
                return Err("Product version must be 1–64 UTF-8 bytes without controls or surrounding whitespace".into());
            }
        }
        if let Some(path) = &self.icon {
            validate_icon_path(path)?;
        }
        self.localization.validate()?;
        self.saves.validate()?;
        if let Some(size) = self.initial_size {
            if !(MIN_WINDOW_SIZE.width..=MAX_WINDOW_SIZE.width).contains(&size.width)
                || !(MIN_WINDOW_SIZE.height..=MAX_WINDOW_SIZE.height).contains(&size.height)
            {
                return Err(format!(
                    "Initial size must be {}–{} wide and {}–{} high in logical pixels.",
                    MIN_WINDOW_SIZE.width,
                    MAX_WINDOW_SIZE.width,
                    MIN_WINDOW_SIZE.height,
                    MAX_WINDOW_SIZE.height
                ));
            }
        }
        if let Some(size) = self.pixel_size {
            if !(MIN_PIXEL_SIZE.width..=MAX_PIXEL_SIZE.width).contains(&size.width)
                || !(MIN_PIXEL_SIZE.height..=MAX_PIXEL_SIZE.height).contains(&size.height)
            {
                return Err(format!(
                    "Pixel size must be {}–{} wide and {}–{} high in pixels.",
                    MIN_PIXEL_SIZE.width,
                    MAX_PIXEL_SIZE.width,
                    MIN_PIXEL_SIZE.height,
                    MAX_PIXEL_SIZE.height
                ));
            }
        }
        Ok(())
    }

    /// The Pixel Size as width and height, when one is set.
    pub fn pixel_size(&self) -> Option<[u32; 2]> {
        self.pixel_size.map(|size| [size.width, size.height])
    }

    pub fn effective_title(&self, default_title: &str) -> String {
        self.title
            .clone()
            .unwrap_or_else(|| format!("Rot Engine | {default_title}"))
    }

    pub fn effective_mode(&self) -> PlayerWindowMode {
        self.mode.unwrap_or_default()
    }

    pub fn effective_size(&self) -> PlayerWindowSize {
        self.initial_size.unwrap_or(DEFAULT_WINDOW_SIZE)
    }

    pub fn effective_quality(&self) -> PlayerQuality {
        self.quality.unwrap_or_default()
    }

    pub fn effective_render_scale(&self) -> rot_scene::quality::RenderScale {
        self.render_scale.unwrap_or_default()
    }

    /// The project's quality: its starting level, Render Scale and levels.
    pub fn quality_settings(&self) -> rot_scene::quality::QualitySettings {
        rot_scene::quality::QualitySettings {
            start: self.effective_quality(),
            render_scale: self.effective_render_scale(),
            levels: self.quality_levels,
        }
    }

    /// What a game view draws with when the game starts.
    pub fn resolved_quality(&self) -> rot_scene::quality::ResolvedQuality {
        let settings = self.quality_settings();
        settings.resolve(settings.start())
    }

    pub fn validate_project(&self) -> Result<(), String> {
        self.validate()?;
        if self
            .icon
            .as_ref()
            .is_some_and(|path| !path.starts_with("Assets/"))
        {
            return Err("Player icon must be a PNG inside the project's Assets folder".into());
        }
        Ok(())
    }

    /// Read a validated icon relative to the project or the owning app.json.
    pub fn read_icon(
        &self,
        root: &ResourceRoot,
    ) -> Result<Option<(Vec<u8>, crate::egui::IconData)>, String> {
        let Some(path) = &self.icon else {
            return Ok(None);
        };
        validate_icon_path(path)?;
        let bytes = root.read_unlinked(path, MAX_ICON_BYTES)?;
        let dimensions = bytes
            .strip_prefix(b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR")
            .and_then(|header| header.get(..8))
            .map(|size| {
                let width = u32::from_be_bytes(size[..4].try_into().unwrap());
                let height = u32::from_be_bytes(size[4..].try_into().unwrap());
                (width, height)
            });
        let Some((width, height)) = dimensions.filter(|&(width, height)| {
            (1..=MAX_ICON_EDGE).contains(&width) && (1..=MAX_ICON_EDGE).contains(&height)
        }) else {
            return Err(format!("Player icon {path:?} must be a PNG of at most {MAX_ICON_EDGE} × {MAX_ICON_EDGE} pixels"));
        };
        let texture = rot_assets::decode_png(&bytes)
            .map_err(|error| format!("Player icon {path:?}: {error}"))?;
        let rgba = texture
            .mips
            .into_iter()
            .next()
            .ok_or("Player icon has no pixels")?
            .bytes;
        Ok(Some((
            bytes,
            crate::egui::IconData {
                rgba,
                width,
                height,
            },
        )))
    }
}

fn validate_icon_path(path: &str) -> Result<(), String> {
    if resource_path(path).is_err()
        || path.contains([':', '*', '?', '<', '>', '|', '"'])
        || path.split('/').any(|part| part.ends_with([' ', '.']))
        || !Path::new(path)
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("png"))
    {
        return Err("Player icon must be a portable project-relative PNG path".into());
    }
    Ok(())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreationManifest {
    pub format: String,
    pub version: u32,
    pub title: String,
    /// Project-wide persistence identity. Legacy packages use the root title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_name: Option<String>,
    #[serde(default, skip_serializing_if = "PlayerWindow::is_default")]
    pub player: PlayerWindow,
    #[serde(
        default,
        skip_serializing_if = "rot_scene::input::InputSettings::is_default"
    )]
    pub input: rot_scene::input::InputSettings,
    #[serde(default, skip_serializing_if = "AudioMixerSettings::is_default")]
    pub audio: AudioMixerSettings,
    #[serde(
        default,
        skip_serializing_if = "rot_scene::physics_settings::PhysicsSettings::is_default"
    )]
    pub physics: rot_scene::physics_settings::PhysicsSettings,
    /// The project's Game Variables and their defaults.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "rot_scene::game_variables::deserialize_checked"
    )]
    pub game_variables: Vec<rot_scene::game_variables::GameVariable>,
    /// The project's Shader Values and their defaults.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "rot_scene::shader_values::deserialize_checked"
    )]
    pub shader_values: Vec<rot_scene::shader_values::ShaderValue>,
    pub scene: String,
    #[serde(deserialize_with = "unique_meshes")]
    pub meshes: BTreeMap<String, String>,
    /// Descriptor3 preserves the immutable import interpretation per mesh.
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "unique_normal_policies"
    )]
    pub mesh_normal_policies: BTreeMap<String, rot_assets::MeshNormalPolicy>,
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "unique_meshes"
    )]
    pub textures: BTreeMap<String, String>,
    /// Descriptor4 requires an explicit interpretation for every texture ID,
    /// including an empty map when there are no textures. Older descriptors omit it.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "unique_optional_mapping"
    )]
    pub texture_roles: Option<BTreeMap<String, rot_assets::TextureRole>>,
    /// Descriptor6 carries the exact authored and retained-history WAV closure.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "unique_optional_mapping"
    )]
    pub sounds: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub streamed_sounds: BTreeSet<String>,
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "unique_mapping"
    )]
    pub cooked_sounds: BTreeMap<String, rot_assets::audio_cook::CookedSoundPin>,
    /// Descriptor7 carries the accepted `rot-clip` payload for every clip a
    /// current Scene22 animation binding uses, including an empty map.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "unique_optional_mapping"
    )]
    pub animations: Option<BTreeMap<String, String>>,
    /// Descriptors1–4 keep their original integer-millisecond contract.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_tick"
    )]
    pub tick_millis: Option<u64>,
    /// Descriptor5 and later carry the exact editor/export fixed quantum.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_tick"
    )]
    pub tick_nanos: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial_camera: Option<InitialCamera>,
    /// A Development Build: the player opens with its pause, step and reset
    /// controls and the Stats overlay. Omitted when false, so a normal
    /// build's descriptor is unchanged; a player older than this field
    /// refuses a development descriptor as an unknown field.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub development: bool,
    /// A texture's own Max Size, Filter and Edges, for textures that set
    /// them. Omitted when none does, so an existing descriptor is unchanged.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub texture_settings: BTreeMap<String, rot_assets::TextureImportSettings>,
    /// The textures and sounds above that no scene names: another language
    /// uses them instead of one it does (`localized-assets.csv`). Omitted
    /// when there are none, so an existing descriptor is unchanged.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub language_assets: BTreeSet<String>,
    /// The beat of each sound whose import settings give one. Omitted when
    /// none does, so an existing descriptor is unchanged.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sound_beats: BTreeMap<String, rot_assets::SoundBeat>,
    /// Atlas pages by ID, which hold pictures of sprites and tilemaps.
    /// Omitted when there are none, so an existing descriptor is unchanged.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub atlas_pages: BTreeMap<String, AtlasPage>,
}

/// One packed page of a build.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AtlasPage {
    pub path: String,
    pub filter: rot_assets::TextureFilterMode,
    pub padding: u32,
    /// Left, top, width and height in pixels by the picture's asset ID.
    pub sprites: BTreeMap<String, [u32; 4]>,
}

// A present null is invalid, rather than becoming an omitted time unit.
fn present_tick<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<u64>, D::Error> {
    u64::deserialize(deserializer).map(Some)
}

fn unique_meshes<'de, D>(deserializer: D) -> Result<BTreeMap<String, String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    unique_mapping(deserializer)
}

fn unique_normal_policies<'de, D>(
    deserializer: D,
) -> Result<BTreeMap<String, rot_assets::MeshNormalPolicy>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    unique_mapping(deserializer)
}

fn unique_optional_mapping<'de, D, T>(
    deserializer: D,
) -> Result<Option<BTreeMap<String, T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    // A present null must not become an omitted old-descriptor field.
    unique_mapping(deserializer).map(Some)
}

fn unique_mapping<'de, D, T>(deserializer: D) -> Result<BTreeMap<String, T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct Unique<T>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for Unique<T> {
        type Value = BTreeMap<String, T>;
        fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
            formatter.write_str("unique resource IDs")
        }
        fn visit_map<M: serde::de::MapAccess<'de>>(
            self,
            mut map: M,
        ) -> Result<Self::Value, M::Error> {
            let mut values = BTreeMap::new();
            while let Some((id, source)) = map.next_entry::<String, T>()? {
                if values.insert(id, source).is_some() {
                    return Err(serde::de::Error::custom("duplicate resource ID"));
                }
            }
            Ok(values)
        }
    }
    deserializer.deserialize_map(Unique(std::marker::PhantomData))
}

fn resource_path(path: &str) -> Result<(), String> {
    if path.is_empty()
        || path.len() > 256
        || Path::new(path).is_absolute()
        || path.contains('\\')
        || path.chars().any(char::is_control)
        || path.split('/').any(|part| matches!(part, "" | "." | ".."))
    {
        return Err(
            "Application resources require bounded relative paths without traversal".into(),
        );
    }
    Ok(())
}

impl CreationManifest {
    /// Resolve once from the root descriptor before entering any startup route
    /// or scene in the build catalog.
    pub fn save_game_name(&self) -> String {
        rot_support::save_data::game_directory_name(
            self.game_name.as_deref().unwrap_or(&self.title),
        )
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.format != FORMAT || !(1..=VERSION).contains(&self.version) {
            return Err(
                "Unsupported application descriptor; expected rot-application version 1 through 7"
                    .into(),
            );
        }
        if self.version == 1 && !self.textures.is_empty() {
            return Err("Application textures require descriptor version 2".into());
        }
        if self.version < 3 && !self.mesh_normal_policies.is_empty() {
            return Err("Mesh normal policies require descriptor version 3".into());
        }
        if self.version >= 3 && !self.meshes.keys().eq(self.mesh_normal_policies.keys()) {
            return Err("Descriptor3 and later require one normal policy per mesh".into());
        }
        if self.version < 4 && self.texture_roles.is_some() {
            return Err("Texture roles require descriptor version 4".into());
        }
        if self.version >= 4 {
            let roles = self
                .texture_roles
                .as_ref()
                .ok_or("Descriptor4 and later require texture_roles, including an empty map")?;
            if !self.textures.keys().eq(roles.keys()) {
                return Err("Descriptor4 and later require exactly one role per texture".into());
            }
        }
        if self.streamed_sounds.iter().any(|id| {
            self.sounds
                .as_ref()
                .is_none_or(|sounds| !sounds.contains_key(id))
        }) {
            return Err("Streamed sounds must be present in the sound map".into());
        }
        for (id, beat) in &self.sound_beats {
            if !(self.sounds.as_ref()).is_some_and(|sounds| sounds.contains_key(id)) {
                return Err("Sound beats must name sounds in the sound map".into());
            }
            beat.validate()
                .map_err(|error| format!("Sound {id}: {error}"))?;
        }
        if self.language_assets.iter().any(|id| {
            !self.textures.contains_key(id)
                && !self
                    .sounds
                    .as_ref()
                    .is_some_and(|sounds| sounds.contains_key(id))
        }) {
            return Err("Language assets must be present in the texture or sound map".into());
        }
        for (id, pin) in &self.cooked_sounds {
            let path = self.sounds.as_ref().and_then(|sounds| sounds.get(id));
            if !pin.validate()
                || path.is_none_or(|path| {
                    rot_assets::sound_extension(path) != Some(rot_assets::audio_cook::EXTENSION)
                })
            {
                return Err(format!("Invalid cooked sound metadata for {id}"));
            }
        }
        if (self.version == NO_ANIMATION_VERSION && self.sounds.is_none())
            || (self.version < NO_ANIMATION_VERSION && self.sounds.is_some())
        {
            return Err(
                "Descriptor6 requires sounds, including an empty map; descriptors1–5 omit it"
                    .into(),
            );
        }
        if (self.version == VERSION) != self.animations.is_some() {
            return Err(
                "Descriptor7 requires animations, including an empty map; descriptors1–6 omit it"
                    .into(),
            );
        }
        validate_title(&self.title)?;
        self.player.validate()?;
        self.input.validate().map_err(|error| error.to_string())?;
        self.audio.validate().map_err(|error| error.to_string())?;
        match (self.version, self.tick_millis, self.tick_nanos) {
            (1..=4, Some(millis), None) if (1..=1000).contains(&millis) => {},
            (5..=VERSION, None, Some(nanos)) if (1_000_000..=1_000_000_000).contains(&nanos) => {},
            _ => return Err("Descriptors1–4 require only tick_millis (1–1000); Descriptors5–7 require only tick_nanos (1000000–1000000000).".into()),
        }
        if let Some(camera) = self.initial_camera {
            camera.camera_state()?;
        }
        resource_path(&self.scene)?;
        for (id, path) in self
            .meshes
            .iter()
            .chain(&self.textures)
            .chain(self.sounds.iter().flatten())
            .chain(self.animations.iter().flatten())
        {
            // Use the scene owner's identity grammar rather than a new dialect.
            rot_scene::validate_id(id).map_err(|error| error.to_string())?;
            resource_path(path)?;
        }
        if let Some(sounds) = &self.sounds {
            let mut paths = std::collections::BTreeSet::new();
            for (id, path) in sounds {
                if self.meshes.contains_key(id) || self.textures.contains_key(id) {
                    return Err("Sound IDs cannot overlap mesh or texture mappings".into());
                }
                if rot_assets::sound_extension(path).is_none() || !paths.insert(path) {
                    return Err(
                        "Application sounds require unique supported audio resource paths".into(),
                    );
                }
            }
        }
        for (id, page) in &self.atlas_pages {
            rot_scene::validate_id(id).map_err(|error| error.to_string())?;
            resource_path(&page.path)?;
        }
        if let Some(animations) = &self.animations {
            let mut paths = std::collections::BTreeSet::new();
            for (id, path) in animations {
                if self.meshes.contains_key(id)
                    || self.textures.contains_key(id)
                    || self
                        .sounds
                        .as_ref()
                        .is_some_and(|sounds| sounds.contains_key(id))
                {
                    return Err(
                        "Animation clip IDs cannot overlap mesh, texture or sound mappings".into(),
                    );
                }
                if !path.ends_with(".json") || !paths.insert(path) {
                    return Err(
                        "Application animations require unique JSON clip resource paths".into(),
                    );
                }
            }
        }
        Ok(())
    }

    pub fn load(root: &ResourceRoot) -> Result<Self, String> {
        let bytes = root.read(DESCRIPTOR_NAME, MAX_DESCRIPTOR_BYTES)?;
        let raw: serde_json::Value = serde_json::from_slice(&bytes)
            .map_err(|error| format!("Invalid {DESCRIPTOR_NAME}: {error}"))?;
        if raw["version"].as_u64().is_some_and(|version| version < 4)
            && raw.get("texture_roles").is_some()
        {
            return Err("Texture roles require descriptor version 4".into());
        }
        if raw["version"].as_u64().is_some_and(|version| version < 3)
            && raw.get("mesh_normal_policies").is_some()
        {
            return Err("Mesh normal policies require descriptor version 3".into());
        }
        if raw["version"].as_u64().is_some_and(|version| version < 5)
            && raw.get("tick_nanos").is_some()
        {
            return Err("Nanosecond ticks require descriptor version 5".into());
        }
        if raw["version"].as_u64().is_some_and(|version| version >= 5)
            && raw.get("tick_millis").is_some()
        {
            return Err("Descriptors5–7 use tick_nanos; tick_millis must be absent".into());
        }
        let manifest: Self = serde_json::from_slice(&bytes)
            .map_err(|error| format!("Invalid {DESCRIPTOR_NAME}: {error}"))?;
        manifest.validate()?;
        Ok(manifest)
    }

    pub fn tick_duration(&self) -> Duration {
        match (self.version, self.tick_millis, self.tick_nanos) {
            (1..=4, Some(millis), None) => Duration::from_millis(millis),
            (5..=VERSION, None, Some(nanos)) => Duration::from_nanos(nanos),
            // Invalid caller-constructed DTOs cannot select a fallback unit;
            // load/validate rejects them, and runtime scheduling rejects zero.
            _ => Duration::ZERO,
        }
    }

    pub fn load_runtime_scene(&self, root: &ResourceRoot) -> Result<RuntimeScene, String> {
        self.validate()?;
        self.runtime_scene(self.load_snapshot(root)?)
    }

    pub fn uses_cooked_scene(&self) -> bool {
        Path::new(&self.scene)
            .extension()
            .and_then(|ext| ext.to_str())
            == Some(rot_scene::cooked_scene::EXTENSION)
    }

    fn load_snapshot(&self, root: &ResourceRoot) -> Result<SceneSnapshot, String> {
        use rot_scene::cooked_scene;
        if self.uses_cooked_scene() {
            let bytes = root.read(&self.scene, cooked_scene::MAX_BYTES)?;
            return cooked_scene::decode(&bytes)
                .map(SceneSnapshot::Components)
                .map_err(|error| format!("scene resource {}: {error}", self.scene));
        }
        SceneSnapshot::from_file(root.open_regular(&self.scene)?).map_err(snapshot_error)
    }

    fn runtime_scene(&self, snapshot: SceneSnapshot) -> Result<RuntimeScene, String> {
        let scene = RuntimeScene::from_document(snapshot)?;
        if let Some(version) = scene.loaded_legacy_version {
            self.validate_version_requirements(
                version,
                !scene.active_animation_clip_ids()?.is_empty(),
            )?;
        } else {
            let clips = scene.active_animation_clip_ids()?;
            if !clips.is_empty() && self.version < VERSION {
                return Err("Scene22 imported_transform_animation requires descriptor version 7, and descriptor7 requires Scene22".into());
            }
            if let Some(animations) = &self.animations {
                if !animations.keys().eq(clips.iter()) {
                    return Err(
                        "Application animation clips differ from the scene's animation bindings"
                            .into(),
                    );
                }
            }
        }
        let dependencies = scene.draw_dependencies()?;
        for id in &dependencies.meshes {
            if !self.meshes.contains_key(id) {
                return Err(format!("Application is missing the required mesh {id}."));
            }
        }
        if let Some(roles) = &self.texture_roles {
            for (id, role) in &dependencies.texture_roles {
                match roles.get(id) {
                    Some(actual) if actual == role => {}
                    Some(_) => {
                        return Err(format!(
                            "Application texture {id} has the wrong role for its material slot."
                        ))
                    }
                    None if self.only_packed(&dependencies, id) => {}
                    None => {
                        return Err(format!("Application is missing the required texture {id}."))
                    }
                }
            }
        }
        if let Some(animations) = &self.animations {
            let clips = scene.active_animation_clip_ids()?;
            if !animations.keys().eq(clips.iter()) {
                return Err(
                    "Application animation clips differ from the scene's animation bindings".into(),
                );
            }
        }
        let referenced = scene.sound_asset_references();
        match &self.sounds {
            Some(_) if referenced.uses_sound && self.scene_sounds().eq(&referenced.assets) => {}
            None if !referenced.uses_sound => {}
            _ => {
                return Err(
                    "Application sound mappings differ from the scene and its retained history"
                        .into(),
                )
            }
        }
        // Older descriptors could carry fallback framing alongside cameras
        // that were not yet selected by priority. Keep accepting them.
        if self.initial_camera.is_some()
            && scene
                .scene()
                .designated_camera()
                .is_some_and(|(owner, camera, _)| {
                    camera.enabled
                        && scene
                            .scene()
                            .validate()
                            .is_ok_and(|hierarchy| hierarchy.effectively_enabled[owner])
                })
        {
            return Err(
                "Remove legacy initial camera framing when the scene owns a player view.".into(),
            );
        }
        Ok(scene)
    }

    pub fn load_session(&self, root: &ResourceRoot) -> Result<Session, String> {
        self.validate()?;
        let snapshot = self.load_snapshot(root)?;
        let SceneSnapshot::Legacy(session) = snapshot else {
            return Err("Component scenes use load_runtime_scene.".into());
        };
        self.validate_behavior_scene(&session)?;
        Ok(*session)
    }

    fn validate_version_requirements(&self, version: u32, animated: bool) -> Result<(), String> {
        if animated != (self.version >= VERSION) {
            return Err("Scene22 imported_transform_animation requires descriptor version 7, and descriptor7 requires Scene22".into());
        }
        if version >= 17 && self.version < 5 {
            return Err("Scene17 runtime_hud_panels requires descriptor version 5".into());
        }
        if version >= 16 && self.version < 5 {
            return Err("Scene16 runtime_hud_controls requires descriptor version 5".into());
        }
        if version >= 15 && self.version < 5 {
            return Err("Scene15 runtime_hud requires descriptor version 5".into());
        }
        if version >= 14 && self.version < 5 {
            return Err("Scene14 lifecycle_commands requires descriptor version 5".into());
        }
        if version >= 13 && self.version < 5 {
            return Err("Scene13 runtime_state requires descriptor version 5".into());
        }
        if version >= 12 && self.version < 5 {
            return Err("Scene12 spatial_queries requires descriptor version 5".into());
        }
        if version >= 11 && self.version < 5 {
            return Err("Scene11 input_actions requires descriptor version 5".into());
        }
        if version >= 10 && self.version < 4 {
            return Err("Scene10 roughness_maps requires descriptor version 4".into());
        }
        Ok(())
    }

    fn validate_behavior_scene(&self, session: &Session) -> Result<(), String> {
        let animated = session.loaded_format_version() >= rot_scene::ANIMATION_FORMAT_VERSION;
        self.validate_version_requirements(session.loaded_format_version(), animated)?;
        if let Some(animations) = &self.animations {
            let clips: std::collections::BTreeSet<&str> = session
                .scene()
                .animations
                .values()
                .map(|binding| binding.clip.as_str())
                .collect();
            if !animations.keys().map(String::as_str).eq(clips) {
                return Err(
                    "Application animation clips differ from the scene's animation bindings".into(),
                );
            }
        }
        let referenced = session.sound_asset_references();
        match &self.sounds {
            Some(_) if referenced.uses_sound && self.scene_sounds().eq(&referenced.assets) => {}
            None if !referenced.uses_sound => {}
            _ => {
                return Err(
                    "Application sound mappings differ from the scene and its retained history"
                        .into(),
                )
            }
        }
        if self.initial_camera.is_some() && session.scene().player_view.is_some() {
            return Err(
                "Remove legacy initial camera framing when the scene owns a player view".into(),
            );
        }
        Ok(())
    }

    /// The textures a scene itself names, with their roles.
    fn scene_textures(&self) -> impl Iterator<Item = (&String, &rot_assets::TextureRole)> {
        self.texture_roles
            .iter()
            .flatten()
            .filter(|(id, _)| !self.language_assets.contains(*id))
    }

    /// Whether an atlas page alone holds the picture: only sprites and
    /// tilemaps draw it, so the package has no texture of its own for it.
    fn only_packed(&self, dependencies: &DrawDependencies, id: &str) -> bool {
        !self.textures.contains_key(id)
            && dependencies.sprite_textures.contains(id)
            && !dependencies.shared_textures.contains(id)
            && (self.atlas_pages.values()).any(|page| page.sprites.contains_key(id))
    }

    /// The sounds a scene itself names.
    fn scene_sounds(&self) -> impl Iterator<Item = &String> {
        self.sounds
            .iter()
            .flat_map(BTreeMap::keys)
            .filter(|id| !self.language_assets.contains(*id))
    }

    pub fn sound_pin(
        &self,
        root: &ResourceRoot,
        id: &str,
        path: &str,
    ) -> Result<rot_assets::ResourcePin, String> {
        let pin = if let Some(pin) = self.cooked_sounds.get(id).copied() {
            root.sound_stream(path, Some(pin))?;
            pin.source_pin()
        } else {
            root.sound_pin(path)?
        };
        Ok(pin.with_beat(self.sound_beats.get(id).copied()))
    }

    pub fn load_sounds(&self, root: &ResourceRoot) -> Result<crate::audio::Sounds, String> {
        self.validate()?;
        self.load_sound_files(root, |_| true)
    }

    /// The sounds whose ID is `wanted`, within the limit for one scene.
    fn load_sound_files(
        &self,
        root: &ResourceRoot,
        wanted: impl Fn(&str) -> bool,
    ) -> Result<crate::audio::Sounds, String> {
        let mut sounds = BTreeMap::new();
        let mut total_bytes = 0;
        let all = self.sounds.iter().flat_map(BTreeMap::keys);
        for id in all.filter(|id| wanted(id)) {
            let sound = self.load_sound(root, id)?;
            total_bytes += sound.payload_bytes();
            if total_bytes > rot_assets::MAX_SOUND_RESOLVED_BYTES {
                return Err("Application samples exceed MAX_SOUND_RESOLVED_BYTES".into());
            }
            sounds.insert(id.clone(), sound);
        }
        Ok(sounds)
    }

    fn load_sound(
        &self,
        root: &ResourceRoot,
        id: &str,
    ) -> Result<Arc<rot_assets::ResolvedSound>, String> {
        let path = self
            .sounds
            .as_ref()
            .and_then(|sounds| sounds.get(id))
            .ok_or_else(|| format!("sound {id} is not in this build"))?;
        let cooked = self.cooked_sounds.get(id).copied();
        let clip = if self.streamed_sounds.contains(id) {
            rot_assets::ResolvedSound::Streaming(root.sound_stream(path, cooked)?)
        } else {
            let source = root.read(path, rot_assets::MAX_SOUND_SOURCE_BYTES)?;
            if cooked.is_some_and(|pin| {
                !pin.matches_header(&source)
                    || rot_assets::ResourcePin::sound(&source).source_sha256() != pin.encoded_sha256
            }) {
                return Err(format!("Cooked sound {id} differs from its package pin"));
            }
            let clip = rot_assets::decode_sound_source(path, &source)
                .map_err(|error| format!("sound {id}: {error}"))?;
            rot_assets::ResolvedSound::Decoded(Arc::new(clip))
        };
        if cooked.is_some_and(|pin| pin.metadata != clip.metadata()) {
            return Err(format!(
                "Cooked sound {id} differs from its accepted metadata"
            ));
        }
        let beat = self.sound_beats.get(id).copied();
        Ok(Arc::new(clip.with_beat(beat)))
    }

    pub fn load_textures(&self, root: &ResourceRoot) -> Result<TextureMap, String> {
        self.validate()?;
        self.load_texture_files(root, |_| true)
    }

    /// The textures whose ID is `wanted`, within the limit for one scene.
    fn load_texture_files(
        &self,
        root: &ResourceRoot,
        wanted: impl Fn(&str) -> bool,
    ) -> Result<TextureMap, String> {
        let mut textures = TextureMap::new();
        let mut bytes = 0;
        for id in self.textures.keys().filter(|id| wanted(id)) {
            let texture = self.load_texture(root, id)?;
            bytes = super::checked_texture_bytes(
                bytes,
                texture.payload_bytes().max(texture.fallback_upload_bytes()),
            )
            .map_err(|error| {
                format!("texture {id}: {error}; reduce the creation's texture content")
            })?;
            textures.insert(id.clone(), texture);
        }
        Ok(textures)
    }

    fn load_texture(
        &self,
        root: &ResourceRoot,
        id: &str,
    ) -> Result<Arc<rot_assets::Texture>, String> {
        let path = self
            .textures
            .get(id)
            .ok_or_else(|| format!("texture {id} is not in this build"))?;
        let role = self
            .texture_roles
            .as_ref()
            .and_then(|roles| roles.get(id))
            .copied()
            .unwrap_or(rot_assets::TextureRole::BaseColor);
        let texture = root.texture_with_role(path, role)?;
        let Some(settings) = self.texture_settings.get(id) else {
            return Ok(texture);
        };
        settings
            .validate()
            .map_err(|error| format!("texture {id}: {error}"))?;
        Ok(Arc::new(settings.apply(Arc::unwrap_or_clone(texture))))
    }

    /// The pages, with `textures` the ones the package holds beside them.
    pub fn load_atlases(
        &self,
        root: &ResourceRoot,
        textures: &TextureMap,
    ) -> Result<Option<Arc<rot_assets::AtlasMap>>, String> {
        if self.atlas_pages.is_empty() {
            return Ok(None);
        }
        let mut map = rot_assets::AtlasMap::default();
        for (id, page) in &self.atlas_pages {
            let role = rot_assets::TextureRole::BaseColor;
            let mut texture = Arc::unwrap_or_clone(root.texture_with_role(&page.path, role)?);
            texture.sampling.filter = page.filter;
            texture.sampling.edges = rot_assets::TextureEdgeMode::Clamp;
            let page = rot_assets::atlas::Page {
                id: id.clone(),
                texture: Arc::new(texture),
                compression: Default::default(),
                padding: page.padding,
                sprites: page.sprites.clone(),
            };
            page.validate()
                .map_err(|error| format!("atlas page {id}: {error}"))?;
            map.insert(&Arc::new(page), textures);
        }
        Ok(Some(Arc::new(map)))
    }

    pub fn load_meshes(&self, root: &ResourceRoot) -> Result<MeshMap, String> {
        self.validate()?;
        self.load_mesh_files(root, |_| true)
    }

    fn load_mesh(&self, root: &ResourceRoot, id: &str) -> Result<Arc<rot_assets::Mesh>, String> {
        let path = self
            .meshes
            .get(id)
            .ok_or_else(|| format!("mesh {id} is not in this build"))?;
        let policy = self.mesh_normal_policies.get(id).copied();
        root.mesh_with_normal_policy(path, policy.unwrap_or(rot_assets::MeshNormalPolicy::Flat))
    }

    /// The meshes whose ID is `wanted`, within the limit for one scene.
    fn load_mesh_files(
        &self,
        root: &ResourceRoot,
        wanted: impl Fn(&str) -> bool,
    ) -> Result<MeshMap, String> {
        let mut meshes = MeshMap::new();
        let mut bytes = 0;
        for id in self.meshes.keys().filter(|id| wanted(id)) {
            let mesh = self.load_mesh(root, id)?;
            bytes = super::checked_mesh_bytes(bytes, mesh.payload_bytes()).map_err(|error| {
                format!("mesh {id}: {error}; reduce the creation's mesh content")
            })?;
            meshes.insert(id.clone(), mesh);
        }
        Ok(meshes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mesh_lod_dependencies_allow_missing_alternates_and_reject_unrelated_manifest_meshes() {
        use component_scene::MeshLodLevel;
        let mut legacy = Scene::empty("lod-assets");
        let mut object = rot_scene::Object::cube("prop", None);
        object.mesh = Some("required".into());
        legacy.objects.push(object);
        let mut scene = ComponentScene::from_legacy(&Session::new(legacy).unwrap()).unwrap();
        let Component::MeshRenderer { lod_levels, .. } = &mut scene.objects[0].components[0].kind
        else {
            panic!("expected Mesh Renderer");
        };
        for (asset, screen_height) in [("available-alt", 0.5), ("missing-alt", 0.25)] {
            lod_levels.push(MeshLodLevel {
                screen_height,
                geometry: Geometry::Imported {
                    asset: asset.into(),
                },
            });
        }
        let mut dependencies = DrawDependencies::from_components(&scene).unwrap();
        assert_eq!(dependencies.meshes, BTreeSet::from(["required".into()]));
        let mut package = BTreeMap::from([
            ("required".into(), "required.obj".into()),
            ("available-alt".into(), "available.obj".into()),
        ]);
        assert!(dependencies.matches_meshes(&package));
        package.insert("unrelated".into(), "unrelated.obj".into());
        assert!(!dependencies.matches_meshes(&package));
        package.remove("required");
        package.remove("unrelated");
        assert!(!dependencies.matches_meshes(&package));

        let project = tempfile::tempdir().unwrap();
        std::fs::write(
            project.path().join("available.obj"),
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
        )
        .unwrap();
        let mut store = rot_assets::AssetStore::open(project.path()).unwrap();
        store.import("available-alt", "available.obj").unwrap();
        dependencies.include_available_lods(Some(&store));
        assert_eq!(
            dependencies.meshes,
            BTreeSet::from(["required".into(), "available-alt".into()])
        );
    }
    use crate::Content;

    #[test]
    fn build_clip_closure_keeps_blend_children_and_disabled_prefab_motions() {
        use rot_scene::{
            component_scene::{AnimatorStart, ComponentInstance, ObjectNode, RuntimePrefab},
            AnimationBinding, Transform,
        };

        let scene_with_animator =
            |name: &str, child_clip: &str| {
                let mut scene =
                    ComponentScene::from_legacy(&Session::new(Scene::empty(name)).unwrap())
                        .unwrap();
                let object = |id: &str, parent: Option<String>| ObjectNode {
                    id: id.into(),
                    name: id.into(),
                    enabled: true,
                    parent,
                    tags: Vec::new(),
                    layer: 0,
                    layer_generation: 0,
                    transform: Transform::default(),
                    components: Vec::new(),
                };
                scene.objects = vec![object("rig", None), object("leg", Some("rig".into()))];
                scene.objects[0].components.push(ComponentInstance {
                id: "animator".into(),
                enabled: true,
                kind: Component::Animator {
                    binding: AnimationBinding {
                        clip: "model_clip".into(),
                        looping: true,
                        targets: BTreeMap::from([("Leg".into(), "leg".into())]),
                    },
                    start_playback: AnimatorStart::OnPlay {},
                    playback_speed: 1.0,
                    state_machine: Some(serde_json::from_value(serde_json::json!({
                        "entry_state": "Locomotion",
                        "parameters": { "speed": { "type": "float" } },
                        "states": [{
                            "name": "Locomotion",
                            "blend": { "parameter": "speed", "children": [
                                { "clip": "idle", "threshold": 0.0 },
                                { "clip": child_clip, "threshold": 1.0 }
                            ] },
                            "events": [{ "name": "Footstep", "time": 0.5, "clip": child_clip }]
                        }]
                    })).unwrap()),
                    root_motion: None,
                },
            });
                scene
            };

        let scene = scene_with_animator("level", "walk");
        let mut bytes = Vec::new();
        scene.write_json(&mut bytes).unwrap();
        let decoded = ComponentScene::read_json(bytes.as_slice()).unwrap();
        assert_eq!(decoded, scene);
        assert_eq!(
            RuntimeScene::from_components(Box::new(decoded))
                .unwrap()
                .active_animation_clip_ids()
                .unwrap(),
            BTreeSet::from(["idle".into(), "model_clip".into(), "walk".into()])
        );

        let mut scene = scene;
        scene.objects[0].components[0].enabled = false;
        assert!(RuntimeScene::from_components(Box::new(scene.clone()))
            .unwrap()
            .active_animation_clip_ids()
            .unwrap()
            .is_empty());
        assert!(scene.all_animation_clip_ids().contains("walk"));

        let mut prefab = scene_with_animator("prefab", "run");
        prefab.objects[0].components[0].enabled = false;
        scene.runtime_prefabs.insert(
            "prefab".into(),
            RuntimePrefab::new("prefab", prefab).unwrap(),
        );
        assert_eq!(
            RuntimeScene::from_components(Box::new(scene))
                .unwrap()
                .active_animation_clip_ids()
                .unwrap(),
            BTreeSet::from(["idle".into(), "model_clip".into(), "run".into()])
        );
    }

    #[test]
    fn shader_textures_are_base_color_or_data_dependencies() {
        let shaded = OpaqueMaterial {
            shader_textures: vec![
                rot_scene::ShaderTexture {
                    texture: Some("noise".into()),
                    linear: true,
                },
                rot_scene::ShaderTexture {
                    texture: Some("decal".into()),
                    linear: false,
                },
            ],
            ..Default::default()
        };
        assert_eq!(
            texture_roles([&shaded].into_iter()).unwrap(),
            [
                ("decal".into(), TextureRole::BaseColor),
                ("noise".into(), TextureRole::Data)
            ]
            .into()
        );
        // An empty slot is no dependency.
        let empty = OpaqueMaterial {
            shader_textures: vec![rot_scene::ShaderTexture::default()],
            ..Default::default()
        };
        assert!(texture_roles([&empty].into_iter()).unwrap().is_empty());
        // One texture cannot be both colour and data; the error names both.
        let colour = OpaqueMaterial {
            base_color_texture: Some("noise".into()),
            ..Default::default()
        };
        let error = texture_roles([&colour, &shaded].into_iter()).unwrap_err();
        assert!(
            error.contains("noise is used as Base Color and as Linear data"),
            "{error}"
        );
    }

    /// What `Object:add_component` lets a script name is what a build
    /// packages, whether or not the object that names it is drawn.
    #[test]
    fn everything_an_added_component_can_name_is_packaged() {
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("kit")).unwrap()).unwrap();
        scene.materials.insert(
            "brick".into(),
            OpaqueMaterial {
                base_color_texture: Some("brick-image".into()),
                ..Default::default()
            },
        );
        let rows = [
            serde_json::json!({"type": "mesh_renderer", "tint": [1, 1, 1, 1], "material": "brick",
                "geometry": {"type": "imported", "asset": "rock"}}),
            serde_json::json!({"type": "sprite_renderer", "texture": "logo"}),
            serde_json::json!({"type": "particle_system", "texture": "smoke", "mesh": {
                "geometry": {"type": "imported", "asset": "chunk"}, "material": "brick"}}),
            serde_json::json!({"type": "lens_flare",
                "elements": [{"shape": "texture", "texture": "star"}, {}]}),
            serde_json::json!({"type": "tilemap", "texture": "tiles"}),
            serde_json::json!({"type": "decal", "texture": "crack",
                "normal_texture": "crack-normal"}),
            serde_json::json!({"type": "audio_source", "clip": "hum"}),
        ];
        for mut part in rows {
            let id = part["type"].as_str().unwrap().to_owned();
            part["id"] = format!("{id}-part").into();
            part["enabled"] = false.into();
            scene.objects.push(
                serde_json::from_value(serde_json::json!({"id": id, "name": id, "enabled": false,
                    "parent": null, "components": [part], "transform": {"translation": [0, 0, 0],
                        "rotation": [0, 0, 0], "scale": [1, 1, 1]}}))
                .unwrap(),
            );
        }
        let packaged = DrawDependencies::from_components(&scene).unwrap();
        let carried = rot_scene::component_edit::CarriedAssets::of(&scene);
        let role = |ids: &BTreeSet<String>, role| {
            assert!(!ids.is_empty());
            for id in ids {
                assert_eq!(packaged.texture_roles.get(id), Some(&role), "{id}");
            }
        };
        assert_eq!(carried.meshes, packaged.meshes);
        role(&carried.pictures, TextureRole::BaseColor);
        role(&carried.normal_maps, TextureRole::Data);
        role(&["brick-image".into()].into(), TextureRole::BaseColor);
        assert!(carried.materials.contains("brick"));
        assert_eq!(carried.sounds, scene.sound_asset_references().assets);
        assert!(carried.sounds.contains("hum"));
    }

    #[test]
    fn a_lookup_table_is_a_linear_data_dependency() {
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("graded")).unwrap()).unwrap();
        let mut post = rot_scene::PostProcess::default();
        post.color_lookup.texture = Some("grade-lut".into());
        scene.post_process = Some(post.clone());
        let dependencies = DrawDependencies::from_components(&scene).unwrap();
        assert_eq!(
            dependencies.texture_roles,
            [("grade-lut".into(), TextureRole::Data)].into()
        );
        // Used as colour elsewhere, it is refused by name.
        scene.sky_image = Some(rot_scene::SkyImage {
            texture: "grade-lut".into(),
            rotation_degrees: 0.0,
        });
        let Err(error) = DrawDependencies::from_components(&scene) else {
            panic!("a lookup table used as colour was accepted");
        };
        assert_eq!(
            error,
            "Lookup table texture grade-lut requires the Linear data import role."
        );
        // Without a table there is no dependency.
        scene.sky_image = None;
        post.color_lookup.texture = None;
        scene.post_process = Some(post);
        assert!(DrawDependencies::from_components(&scene)
            .unwrap()
            .texture_roles
            .is_empty());
    }

    #[test]
    fn a_decal_normal_map_is_a_linear_data_dependency() {
        use rot_scene::component_scene::{Component, ComponentInstance};
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("dents")).unwrap()).unwrap();
        let decal = |texture: &str| rot_scene::decal::Decal {
            texture: Some(texture.into()),
            normal_texture: Some("crack-normal".into()),
            ..Default::default()
        };
        scene.objects = vec![rot_scene::component_scene::ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "floor-crack".into(),
            name: "Crack".into(),
            enabled: true,
            parent: None,
            transform: Default::default(),
            components: vec![ComponentInstance {
                id: "crack".into(),
                enabled: true,
                kind: Component::Decal(decal("crack")),
            }],
        }];
        assert_eq!(
            DrawDependencies::from_components(&scene)
                .unwrap()
                .texture_roles,
            [
                ("crack".into(), TextureRole::BaseColor),
                ("crack-normal".into(), TextureRole::Data)
            ]
            .into()
        );
        // The same texture as a decal's colour and its Normal Map is refused.
        scene.objects[0].components[0].kind = Component::Decal(decal("crack-normal"));
        let Err(error) = DrawDependencies::from_components(&scene) else {
            panic!("one texture as colour and normal map was accepted");
        };
        assert_eq!(
            error,
            "Decal Normal Map texture crack-normal requires the Linear data import role."
        );
    }

    #[test]
    fn a_lights_cookie_is_a_colour_texture_dependency() {
        let mut scene: ComponentScene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("shade")).unwrap()).unwrap();
        scene.objects = vec![serde_json::from_value(serde_json::json!({
            "id": "sun", "name": "Sun", "enabled": true, "parent": null,
            "transform": {"translation": [0, 0, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]},
            "components": [{"id": "sun-light", "enabled": true, "type": "light",
                "color": [1, 1, 1], "intensity": 1, "kind": {"type": "directional"},
                "cookie": {"texture": "leaves", "size": 4}}]
        }))
        .unwrap()];
        assert_eq!(
            DrawDependencies::from_components(&scene)
                .unwrap()
                .texture_roles,
            [("leaves".into(), TextureRole::BaseColor)].into()
        );
    }

    #[test]
    fn a_material_only_a_script_property_names_is_packaged_with_its_maps() {
        use rot_scene::component_scene::{Component, ComponentInstance, ScriptMovement};
        use rot_scene::{BehaviorBinding, BindingTarget};
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("swaps")).unwrap()).unwrap();
        scene.materials.insert(
            "damaged".into(),
            OpaqueMaterial {
                base_color_texture: Some("cracks".into()),
                roughness_texture: Some("cracks-rough".into()),
                ..Default::default()
            },
        );
        scene.materials.insert(
            "unused".into(),
            OpaqueMaterial {
                base_color_texture: Some("old".into()),
                ..Default::default()
            },
        );
        let mut object = rot_scene::component_scene::ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "door".into(),
            name: "door".into(),
            enabled: true,
            parent: None,
            transform: Default::default(),
            components: Vec::new(),
        };
        let script = |properties| ComponentInstance {
            id: "door-script".into(),
            enabled: true,
            kind: Component::Script {
                binding: BehaviorBinding {
                    target: BindingTarget::Object("door".into()),
                    source_id: "src".into(),
                    enabled: true,
                    properties,
                    state_defaults: Default::default(),
                    commands: Default::default(),
                },
                source_kind: None,
                movement: ScriptMovement::Ordinary,
            },
        };
        object.components.push(script(Default::default()));
        scene.objects.push(object);
        assert!(DrawDependencies::from_components(&scene)
            .unwrap()
            .texture_roles
            .is_empty());
        scene.objects[0].components[0] = script(
            [(
                "damaged".to_owned(),
                rot_scene::PropertyValue::AssetRef(Some("damaged".into())),
            )]
            .into(),
        );
        assert_eq!(
            DrawDependencies::from_components(&scene)
                .unwrap()
                .texture_roles,
            [
                ("cracks".into(), TextureRole::BaseColor),
                ("cracks-rough".into(), TextureRole::Roughness)
            ]
            .into()
        );
    }

    #[test]
    fn terrain_layers_are_base_color_dependencies() {
        let layered = OpaqueMaterial {
            terrain_layers: vec!["grass".into(), "rock".into()],
            ..Default::default()
        };
        assert_eq!(
            texture_roles([&layered].into_iter()).unwrap(),
            [
                ("grass".into(), TextureRole::BaseColor),
                ("rock".into(), TextureRole::BaseColor)
            ]
            .into()
        );
        let conflict = OpaqueMaterial {
            normal_texture: Some("rock".into()),
            ..Default::default()
        };
        assert!(texture_roles([&layered, &conflict].into_iter()).is_err());
    }

    #[test]
    fn terrain_layer_normal_maps_are_normal_dependencies() {
        let layered = OpaqueMaterial {
            terrain_layers: vec!["grass".into(), "rock".into()],
            terrain_layer_normals: vec![None, Some("rock-normal".into())],
            ..Default::default()
        };
        assert_eq!(
            texture_roles([&layered].into_iter()).unwrap(),
            [
                ("grass".into(), TextureRole::BaseColor),
                ("rock".into(), TextureRole::BaseColor),
                ("rock-normal".into(), TextureRole::Normal)
            ]
            .into()
        );
        // The same texture as a layer's colour and another's normal map is
        // refused, as for any two roles.
        let mixed = OpaqueMaterial {
            terrain_layer_normals: vec![Some("rock".into())],
            ..layered.clone()
        };
        assert!(texture_roles([&mixed].into_iter()).is_err());
    }

    #[test]
    fn a_sprite_texture_is_a_base_color_dependency() {
        use rot_scene::{
            component_scene::{ComponentInstance, ObjectNode},
            sprite::SpriteRenderer,
            Transform,
        };
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("level")).unwrap()).unwrap();
        let sprite = |id: &str, texture: Option<&str>| ObjectNode {
            id: id.into(),
            name: id.into(),
            enabled: true,
            parent: None,
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            transform: Transform::default(),
            components: vec![ComponentInstance {
                id: format!("{id}-sprite"),
                enabled: true,
                kind: Component::SpriteRenderer(SpriteRenderer {
                    texture: texture.map(Into::into),
                    ..Default::default()
                }),
            }],
        };
        scene.objects = vec![sprite("hero", Some("hero-image")), sprite("block", None)];
        let mut tiles = sprite("level", None);
        tiles.components[0].kind = Component::Tilemap(rot_scene::tilemap::Tilemap {
            texture: Some("tile-sheet".into()),
            ..Default::default()
        });
        scene.objects.push(tiles);
        let dependencies = DrawDependencies::from_components(&scene).unwrap();
        assert_eq!(
            dependencies.texture_roles,
            [
                ("hero-image".into(), TextureRole::BaseColor),
                ("tile-sheet".into(), TextureRole::BaseColor)
            ]
            .into(),
            "a sprite without a texture adds none; a Tilemap's sheet is one"
        );
        // The same image cannot also be a normal map.
        scene.materials.insert(
            "metal".into(),
            OpaqueMaterial {
                normal_texture: Some("hero-image".into()),
                ..Default::default()
            },
        );
        scene.objects.push(ObjectNode {
            components: vec![ComponentInstance {
                id: "mesh".into(),
                enabled: true,
                kind: Component::MeshRenderer {
                    geometry: Geometry::Cube,
                    tint: [1.0; 4],
                    material: Some("metal".into()),
                    lod_levels: Vec::new(),
                    cross_fade: false,
                    shapes: Default::default(),
                    cast_shadows: Default::default(),
                    is_static: false,
                },
            }],
            ..sprite("crate", None)
        });
        let error = DrawDependencies::from_components(&scene).err().unwrap();
        assert!(
            error
                .contains("Sprite Renderer texture hero-image requires the Base Color import role"),
            "{error}"
        );
    }

    #[test]
    fn a_running_scene_has_no_folders_of_the_hierarchy() {
        let scene = |folders: serde_json::Value| {
            let mut document = serde_json::json!({
                "format":"rot-scene", "format_version":rot_scene::component_scene::FORMAT_VERSION,
                "scene":{"id":"yard","objects":[{
                    "id":"lamp","name":"Lamp","enabled":true,"parent":null,
                    "transform":{"translation":[0,0,0],"rotation":[0,0,0],"scale":[1,1,1]},
                    "components":[]
                }]}
            });
            if !folders.is_null() {
                document["scene"]["folders"] = folders;
            }
            RuntimeScene::from_snapshot(document.to_string().as_bytes())
        };
        let sorted = scene(serde_json::json!({
            "list":[{"id":"lights","name":"Lights"}], "objects":{"lamp":"lights"}
        }))
        .unwrap();
        let plain = scene(serde_json::Value::Null).unwrap();
        assert_eq!(sorted.scene(), plain.scene());
        // A damaged file is still refused.
        assert!(scene(serde_json::json!({"list":[], "objects":{"lamp":"lights"}})).is_err());
    }

    #[test]
    fn component_build_keeps_disabled_and_prefab_only_probe_maps() {
        use rot_scene::component_scene::RuntimePrefab;

        let scene_with_probe = |id: &str| {
            let document = serde_json::json!({
                "format":"rot-scene", "format_version":rot_scene::component_scene::FORMAT_VERSION,
                "scene":{"id":id,"objects":[{
                    "id":"room","name":"Room","enabled":true,"parent":null,
                    "transform":{"translation":[0,0,0],"rotation":[0,0,0],"scale":[1,1,1]},
                    "components":[{"id":"local","enabled":false,"type":"reflection_probe","panorama":id}]
                }]}
            });
            ComponentScene::read_json(document.to_string().as_bytes()).unwrap()
        };
        let mut scene = scene_with_probe("kiln");
        scene.runtime_prefabs.insert(
            "cabin".into(),
            RuntimePrefab::new("cabin", scene_with_probe("attic")).unwrap(),
        );
        let dependencies = DrawDependencies::from_components(&scene).unwrap();
        assert_eq!(
            dependencies.texture_roles,
            [
                ("attic".into(), TextureRole::BaseColor),
                ("kiln".into(), TextureRole::BaseColor),
            ]
            .into()
        );
    }

    #[test]
    fn particle_textures_are_base_color_dependencies_for_disabled_systems_and_prefabs() {
        use rot_scene::{
            component_scene::{ComponentInstance, ObjectNode, RuntimePrefab},
            particles::ParticleSystem,
            Transform,
        };

        let scene_with_particle = |name: &str, texture: &str| {
            let mut scene =
                ComponentScene::from_legacy(&Session::new(Scene::empty(name)).unwrap()).unwrap();
            scene.objects = vec![ObjectNode {
                id: name.into(),
                name: name.into(),
                enabled: true,
                parent: None,
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                transform: Transform::default(),
                components: vec![ComponentInstance {
                    id: "sparks".into(),
                    enabled: false,
                    kind: Component::ParticleSystem(ParticleSystem {
                        texture: Some(texture.into()),
                        ..Default::default()
                    }),
                }],
            }];
            scene
        };
        let mut scene = scene_with_particle("level", "spark");
        let prefab = scene_with_particle("prefab", "dust");
        scene.runtime_prefabs.insert(
            "prefab".into(),
            RuntimePrefab::new("prefab", prefab).unwrap(),
        );
        let dependencies = DrawDependencies::from_components(&scene).unwrap();
        assert_eq!(
            dependencies.texture_roles,
            [
                ("dust".into(), TextureRole::BaseColor),
                ("spark".into(), TextureRole::BaseColor)
            ]
            .into(),
        );

        scene.materials.insert(
            "metal".into(),
            OpaqueMaterial {
                normal_texture: Some("dust".into()),
                ..Default::default()
            },
        );
        scene.objects[0].components.push(ComponentInstance {
            id: "mesh".into(),
            enabled: true,
            kind: Component::MeshRenderer {
                geometry: Geometry::Cube,
                tint: [1.0; 4],
                material: Some("metal".into()),
                lod_levels: Vec::new(),
                cross_fade: false,
                shapes: Default::default(),
                cast_shadows: Default::default(),
                is_static: false,
            },
        });
        let Err(error) = DrawDependencies::from_components(&scene) else {
            panic!("particle texture must conflict with a Normal texture role");
        };
        assert_eq!(
            error,
            "Particle System texture dust requires the Base Color import role."
        );
    }

    #[test]
    fn save_identity_uses_project_name_or_legacy_root_title() {
        let legacy = serde_json::json!({
            "format":"rot-application","version":5,"title":"Existing 世界",
            "scene":"scene.json","meshes":{},"texture_roles":{},"tick_nanos":16_666_667
        });
        let mut manifest: CreationManifest = serde_json::from_value(legacy).unwrap();
        assert_eq!(manifest.save_game_name(), "Existing 世界");
        assert!(serde_json::to_value(&manifest)
            .unwrap()
            .get("game_name")
            .is_none());
        manifest.game_name = Some("Game Project".into());
        assert_eq!(manifest.save_game_name(), "Game Project");
        manifest.game_name = Some("../destination".into());
        assert_eq!(
            manifest.save_game_name(),
            rot_support::save_data::game_directory_name("../destination")
        );
    }

    #[test]
    fn development_flag_is_absent_from_a_normal_descriptor_and_round_trips() {
        // The exact bytes a normal build wrote before the flag existed.
        let normal = concat!(
            r#"{"format":"rot-application","version":5,"title":"Game","scene":"scene.rotscene","#,
            r#""meshes":{},"texture_roles":{},"tick_nanos":16666667}"#
        );
        let manifest: CreationManifest = serde_json::from_str(normal).unwrap();
        assert!(!manifest.development);
        assert_eq!(serde_json::to_string(&manifest).unwrap(), normal);
        let mut development = manifest.clone();
        development.development = true;
        let text = serde_json::to_string(&development).unwrap();
        assert_eq!(
            text,
            normal.replace("16666667}", "16666667,\"development\":true}")
        );
        let reopened: CreationManifest = serde_json::from_str(&text).unwrap();
        assert!(reopened.development);
        reopened.validate().unwrap();
    }

    #[test]
    fn old_descriptor_defaults_gamepad_settings_and_new_values_are_validated() {
        let legacy = serde_json::json!({
            "format":"rot-application","version":5,"title":"Existing Game",
            "scene":"scene.json","meshes":{},"texture_roles":{},"tick_nanos":16_666_667
        });
        let manifest: CreationManifest = serde_json::from_value(legacy.clone()).unwrap();
        manifest.validate().unwrap();
        assert_eq!(manifest.input, rot_scene::input::InputSettings::default());
        assert!(serde_json::to_value(manifest)
            .unwrap()
            .get("input")
            .is_none());
        let mut new = legacy;
        new["input"] = serde_json::json!({"gamepad_dead_zone":0.24});
        let manifest: CreationManifest = serde_json::from_value(new.clone()).unwrap();
        manifest.validate().unwrap();
        assert_eq!(manifest.input.gamepad_dead_zone, 0.24);
        new["input"]["gamepad_dead_zone"] = serde_json::json!(1.5);
        let invalid: CreationManifest = serde_json::from_value(new).unwrap();
        assert!(invalid.validate().is_err());
    }

    #[test]
    fn legacy_manifest_omits_default_physics_and_rejects_invalid_physics() {
        let legacy = serde_json::json!({
            "format":"rot-application","version":5,"title":"Existing Game",
            "scene":"scene.json","meshes":{},"texture_roles":{},"tick_nanos":16_666_667
        });
        let mut manifest: CreationManifest = serde_json::from_value(legacy).unwrap();
        assert!(manifest.physics.is_default());
        assert!(serde_json::to_value(&manifest)
            .unwrap()
            .get("physics")
            .is_none());

        manifest
            .physics
            .set_layer_name(31, Some("Ground".into()))
            .unwrap();
        manifest.physics.set_collision(31, 0, false).unwrap();
        let mut updated = serde_json::to_value(&manifest).unwrap();
        let reopened: CreationManifest = serde_json::from_value(updated.clone()).unwrap();
        assert_eq!(reopened.physics, manifest.physics);
        updated["physics"]["collision_masks"][0] = serde_json::json!(u32::MAX);
        assert!(serde_json::from_value::<CreationManifest>(updated).is_err());
    }

    #[test]
    fn grouped_object_lua_preserves_static_hud_and_refuses_state_labels() {
        use rot_scene::component_scene::{ComponentInstance, Geometry, ObjectNode};
        use rot_scene::hud::{HudLabel, HudPanel, HudSource, HudValueType};
        use rot_scene::{BehaviorBinding, BehaviorSource, BindingTarget};

        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("rail")).unwrap()).unwrap();
        scene.objects = vec![
            ObjectNode {
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                id: "track".into(),
                name: "Track".into(),
                enabled: true,
                parent: None,
                transform: Default::default(),
                components: Vec::new(),
            },
            ObjectNode {
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                id: "trolley".into(),
                name: "Trolley".into(),
                enabled: true,
                parent: Some("track".into()),
                transform: Default::default(),
                components: vec![
                    ComponentInstance {
                        id: "mesh".into(),
                        enabled: true,
                        kind: Component::MeshRenderer {
                            geometry: Geometry::Cube,
                            tint: [1.0; 4],
                            material: None,
                            lod_levels: Vec::new(),
                            cross_fade: false,
                            shapes: Default::default(),
                            cast_shadows: Default::default(),
                            is_static: false,
                        },
                    },
                    ComponentInstance {
                        id: "driver".into(),
                        enabled: true,
                        kind: Component::Script {
                            source_kind: None,
                            movement: Default::default(),
                            binding: BehaviorBinding {
                                target: BindingTarget::Object("trolley".into()),
                                source_id: "drive".into(),
                                enabled: true,
                                commands: BTreeMap::new(),
                                properties: BTreeMap::new(),
                                state_defaults: BTreeMap::new(),
                            },
                        },
                    },
                ],
            },
        ];
        scene.sources.insert(
            "drive".into(),
            BehaviorSource {
                label: None,
                language_id: "lua54".into(),
                host_api_version: 2,
                text: "return {update=function(t) return t end}".into(),
            },
        );
        scene.hud.enabled = true;
        scene.hud.panels.push(HudPanel {
            elements: vec![HudLabel {
                id: "notice".into(),
                source: HudSource::Static {
                    text: "Rail Service".into(),
                },
                enabled_when: None,
            }],
            ..HudPanel::default()
        });
        let runtime = RuntimeScene::from_components(Box::new(scene.clone())).unwrap();
        assert_eq!(runtime.scene().hud, scene.hud);
        scene.hud.panels[0].elements[0].source = HudSource::State {
            binding_id: "driver".into(),
            field: "speed".into(),
            value_type: HudValueType::Number,
            prefix: String::new(),
            suffix: String::new(),
            precision: 0,
        };
        let state_runtime = RuntimeScene::from_components(Box::new(scene.clone())).unwrap();
        assert_eq!(state_runtime.scene().hud, scene.hud);
    }

    #[test]
    fn dense_static_label_hud_keeps_every_component_object() {
        use rot_scene::component_scene::{ComponentInstance, Geometry, ObjectNode};
        use rot_scene::hud::{Hud, HudAnchor, HudLabel, HudPanel, HudSource};

        let base = Session::new(Scene::empty("hud")).unwrap();
        let mut scene = ComponentScene::from_legacy(&base).unwrap();
        scene.objects = (0..5_000)
            .map(|index| ObjectNode {
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                id: format!("node-{index}"),
                name: format!("Node {index}"),
                enabled: true,
                parent: (index != 0).then(|| "node-0".into()),
                transform: Default::default(),
                components: if index != 0 {
                    vec![ComponentInstance {
                        id: format!("mesh-{index}"),
                        enabled: true,
                        kind: Component::MeshRenderer {
                            geometry: Geometry::Cube,
                            tint: [1.0; 4],
                            material: None,
                            lod_levels: Vec::new(),
                            cross_fade: false,
                            shapes: Default::default(),
                            cast_shadows: Default::default(),
                            is_static: false,
                        },
                    }]
                } else {
                    Vec::new()
                },
            })
            .collect();
        scene.hud = Hud {
            enabled: true,
            panels: vec![HudPanel {
                anchor: HudAnchor::BottomRight,
                elements: vec![HudLabel {
                    id: "notice".into(),
                    source: HudSource::Static {
                        text: "Rail Service".into(),
                    },
                    enabled_when: None,
                }],
                ..HudPanel::default()
            }],
        };
        let runtime = RuntimeScene::from_components(Box::new(scene)).unwrap();
        assert_eq!(runtime.scene().objects.len(), 5_000);
        assert_eq!(runtime.scene().hud.panels[0].anchor, HudAnchor::BottomRight);
    }

    #[test]
    fn behavior_selects_undesignated_transform_lenses_and_keeps_disabled_ones_dormant() {
        use rot_scene::{
            component_scene::{CameraView, ComponentInstance},
            BehaviorSource,
        };
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.sources.insert(
            "source".into(),
            BehaviorSource {
                label: None,
                language_id: "lua54".into(),
                host_api_version: 1,
                text: "return {}".into(),
            },
        );
        let owner = &mut scene.objects[0];
        owner.components.push(ComponentInstance {
            id: "object-script".into(),
            enabled: true,
            kind: Component::Script {
                source_kind: None,
                movement: Default::default(),
                binding: rot_scene::BehaviorBinding {
                    target: rot_scene::BindingTarget::Object(owner.id.clone()),
                    source_id: "source".into(),
                    enabled: true,
                    properties: Default::default(),
                    state_defaults: Default::default(),
                    commands: Default::default(),
                },
            },
        });
        assert!(!RuntimeScene::from_components(Box::new(scene.clone()))
            .unwrap()
            .has_player_camera());
        scene.objects.push(rot_scene::component_scene::ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "detached-camera".into(),
            name: "Detached Camera".into(),
            enabled: true,
            parent: None,
            transform: rot_scene::Transform {
                translation: [1., 2., 3.],
                ..Default::default()
            },
            components: vec![ComponentInstance {
                id: "lens".into(),
                enabled: true,
                kind: Component::Camera {
                    priority: 0,
                    output: None,
                    view: CameraView::transform_perspective(45.),
                    post_processing: Default::default(),
                    hidden_layers: 0,
                },
            }],
        });
        assert!(RuntimeScene::from_components(Box::new(scene.clone()))
            .unwrap()
            .has_player_camera());
        scene.gameplay_camera = Some("lens".into());
        assert!(RuntimeScene::from_components(Box::new(scene.clone()))
            .unwrap()
            .has_player_camera());
        scene.objects.last_mut().unwrap().components[0].enabled = false;
        assert!(!RuntimeScene::from_components(Box::new(scene.clone()))
            .unwrap()
            .has_player_camera());
        let owner = scene.objects.last_mut().unwrap();
        owner.components[0].enabled = true;
        owner.enabled = false;
        assert!(!RuntimeScene::from_components(Box::new(scene))
            .unwrap()
            .has_player_camera());
    }

    #[test]
    fn oversized_package_scene_keeps_strict_version_dispatch() {
        let project = tempfile::tempdir().unwrap();
        let root = ResourceRoot::new(project.path()).unwrap();
        let path = project.path().join("scene.json");
        let manifest: CreationManifest = serde_json::from_value(serde_json::json!({
            "format": FORMAT, "version": NO_AUDIO_VERSION, "title": "Roof",
            "scene": "scene.json", "tick_nanos": 16_666_667,
            "meshes": {}, "texture_roles": {}
        }))
        .unwrap();
        let legacy = Session::new(Scene::demo()).unwrap();
        let mut authored = ComponentScene::from_legacy(&legacy).unwrap();
        authored.objects[0].enabled = false;
        let body = serde_json::to_string(&authored).unwrap();
        let limit = rot_scene::MAX_FILE_BYTES as usize;
        let test = |json: String, length: usize| {
            let mut bytes = json.into_bytes();
            bytes.resize(length, b' ');
            std::fs::write(&path, &bytes).unwrap();
            let snapshot = RuntimeScene::from_snapshot(&bytes);
            let packaged = manifest.load_runtime_scene(&root);
            assert_eq!(snapshot.is_ok(), packaged.is_ok());
            packaged
        };
        let envelope = format!(r#"{{"scene":{body},"format_version":23,"format":"rot-scene"}}"#);
        let loaded = test(envelope.clone(), limit + 1).unwrap();
        assert_eq!(loaded.scene(), &authored);
        let legacy_json = String::from_utf8(legacy.snapshot_bytes().unwrap()).unwrap();
        assert!(test(legacy_json.clone(), limit).is_ok());
        assert!(matches!(test(legacy_json, limit + 1), Err(error) if error.contains("1 MiB")));
        assert!(matches!(test(envelope.replace("23,", "24,"), limit + 1),
            Err(error) if error.contains("unsupported scene version 24") && error.contains("1 through 23")));
        assert!(test(
            format!(r#"{{"format_version":23,{}"#, &envelope[1..]),
            limit + 1
        )
        .is_err());
        assert!(test(format!(r#"{{"unknown":true,{}"#, &envelope[1..]), limit + 1).is_err());
        assert!(test(envelope[..envelope.len() - 1].into(), limit + 1).is_err());
    }

    #[test]
    fn oversized_scene_probe_stops_at_the_discriminator() {
        let legacy_prefix = br#"{"format":"rot-scene","format_version":22,"scene":"#;
        let prefix_only =
            |prefix: &[u8]| probe_large_scene(prefix.chain(std::io::repeat(b'x').take(8192)));
        assert!(matches!(
            prefix_only(legacy_prefix),
            Ok(OversizedFormat::Legacy)
        ));
        for prefix in [
            br#"{"format":""#.as_slice(),
            br#"{"format":"rot-scene","format_version":""#,
            br#"""#,
        ] {
            assert!(matches!(prefix_only(prefix), Err(SceneError::Format(error))
                if error.to_string().contains("oversized scene envelope token")
            ));
        }
        let escaped = br#"{"f\u006frmat" :  "r\u006ft-scene", "format_version":23,"scene":"#;
        assert!(matches!(
            prefix_only(escaped),
            Ok(OversizedFormat::Components)
        ));
        let whitespace = " \t\r\n".repeat(512);
        let spaced = format!(
            r#"{whitespace}{{"format":"rot-scene","format_version":{whitespace}23{whitespace},"scene":"#
        );
        assert!(matches!(
            prefix_only(spaced.as_bytes()),
            Ok(OversizedFormat::Components)
        ));
    }

    #[test]
    fn descriptor6_requires_exact_sound_history_and_valid_wav() {
        use rot_scene::{
            BehaviorBinding, BindingTarget, Object, PropertyValue, Scene, Session, SoundRef,
        };
        let project = tempfile::tempdir().unwrap();
        let root = ResourceRoot::new(project.path()).unwrap();
        let scene_path = project.path().join("scene.json");
        let descriptor_path = project.path().join(DESCRIPTOR_NAME);
        let source = project.path().join("cue.wav");
        let mut scene = Scene::empty("audio");
        scene.objects.push(Object::cube("speaker", None));
        let mut session = Session::new(scene).unwrap();
        let mut raw = serde_json::json!({
            "format": FORMAT, "version": NO_AUDIO_VERSION, "title": "Audio",
            "scene": "scene.json", "tick_nanos": 16_666_667,
            "meshes": {}, "texture_roles": {}
        });
        let write = |value: &serde_json::Value| {
            std::fs::write(&descriptor_path, serde_json::to_vec(value).unwrap()).unwrap();
        };
        session.save(&scene_path).unwrap();
        write(&raw);
        let legacy = CreationManifest::load(&root).unwrap();
        assert_eq!(legacy.audio, AudioMixerSettings::default());
        assert!(legacy.load_sounds(&root).unwrap().is_empty());
        legacy.load_session(&root).unwrap();
        raw["sounds"] = serde_json::json!({});
        write(&raw);
        assert!(CreationManifest::load(&root).is_err());
        raw["version"] = NO_ANIMATION_VERSION.into();
        write(&raw);
        assert!(CreationManifest::load(&root)
            .unwrap()
            .load_session(&root)
            .is_err());

        let mut binding = BehaviorBinding {
            target: BindingTarget::Object("speaker".into()),
            source_id: "unbound".into(),
            enabled: false,
            properties: BTreeMap::from([(
                "cue".into(),
                PropertyValue::SoundRef(SoundRef {
                    asset_id: None,
                    gain: 1.,
                    playback: Default::default(),
                }),
            )]),
            commands: Default::default(),
            state_defaults: Default::default(),
        };
        let revision = session
            .set_binding(0, "binding", Some(binding.clone()))
            .unwrap();
        session.save(&scene_path).unwrap();
        CreationManifest::load(&root)
            .unwrap()
            .load_session(&root)
            .unwrap();
        assert!(legacy.load_session(&root).is_err());

        binding.properties.insert(
            "cue".into(),
            PropertyValue::SoundRef(SoundRef {
                asset_id: Some("beep".into()),
                gain: 0.5,
                playback: Default::default(),
            }),
        );
        let revision = session
            .set_binding(revision, "binding", Some(binding))
            .unwrap();
        session.undo(revision).unwrap();
        session.save(&scene_path).unwrap();
        assert!(CreationManifest::load(&root)
            .unwrap()
            .load_session(&root)
            .is_err());
        raw["sounds"] = serde_json::json!({"beep": "cue.wav"});
        write(&raw);
        let manifest = CreationManifest::load(&root).unwrap();
        manifest.load_session(&root).unwrap();
        assert!(manifest.load_sounds(&root).is_err());
        std::fs::write(&source, b"invalid").unwrap();
        assert!(manifest.load_sounds(&root).is_err());
        // PCM16 mono at 8000 Hz, one zero-valued frame.
        std::fs::write(source, b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\x02\0\0\0\0\0").unwrap();
        assert_eq!(
            manifest.load_sounds(&root).unwrap()["beep"]
                .decoded()
                .unwrap()
                .frames
                .as_ref(),
            [[0.; 2]]
        );
        raw["sounds"] = serde_json::json!({"beep": "cue.ogg"});
        write(&raw);
        std::fs::write(
            project.path().join("cue.ogg"),
            include_bytes!("../../rot-assets/tests/fixtures/audio/tone.ogg"),
        )
        .unwrap();
        let clip = CreationManifest::load(&root)
            .unwrap()
            .load_sounds(&root)
            .unwrap();
        assert_eq!(clip["beep"].metadata().sample_rate, 44_100);
        assert_eq!(clip["beep"].metadata().channels, 1);
        raw["streamed_sounds"] = serde_json::json!(["missing"]);
        write(&raw);
        assert!(CreationManifest::load(&root).is_err());
        raw["streamed_sounds"] = serde_json::json!(["beep"]);
        write(&raw);
        let relocated = tempfile::tempdir().unwrap();
        let moved = relocated.path().join("moved");
        std::fs::create_dir(&moved).unwrap();
        for name in [DESCRIPTOR_NAME, "cue.ogg", "scene.json"] {
            std::fs::rename(project.path().join(name), moved.join(name)).unwrap();
        }
        let moved = ResourceRoot::new(moved).unwrap();
        let built = CreationManifest::load(&moved).unwrap();
        built.load_session(&moved).unwrap();
        let sounds = built.load_sounds(&moved).unwrap();
        let rot_assets::ResolvedSound::Streaming(stream) = sounds["beep"].as_ref() else {
            panic!("streamed descriptor resolved as resident samples");
        };
        assert!(stream.decoder().unwrap().decode().unwrap().next().is_some());
        raw["sounds"] = serde_json::Value::Null;
        write(&raw);
        assert!(CreationManifest::load(&root).is_err());
    }

    // Unique risk: a descriptor hides clips under an older version, delivers a
    // closure that differs from the bindings or an invalid clip payload.
    #[test]
    fn descriptor7_delivers_exact_valid_animation_closure() {
        use rot_scene::{AnimationBinding, Group, Object, Scene, Session, Transform};
        let project = tempfile::tempdir().unwrap();
        let root = ResourceRoot::new(project.path()).unwrap();
        let mut scene = Scene::empty("animated");
        scene.objects.push(Object::cube("arm", None));
        scene.hierarchy.groups.insert(
            "owner".into(),
            Group {
                name: None,
                transform: Transform::default(),
            },
        );
        scene.hierarchy.parents.insert("arm".into(), "owner".into());
        let mut session = Session::new(scene).unwrap();
        let binding = AnimationBinding {
            clip: "glb-clip-swing".into(),
            looping: true,
            targets: BTreeMap::from([("Rig/Arm".to_owned(), "arm".to_owned())]),
        };
        session.set_animation(0, "owner", Some(binding)).unwrap();
        session.save(project.path().join("scene.json")).unwrap();
        let clip = br#"{"format":"rot-clip","version":1,"duration":2.0,"tracks":[{"node":"Rig/Arm","property":"translation","interpolation":"linear","times":[0.0,2.0],"values":[[0.0,0.0,0.0],[2.0,0.0,0.0]]}]}"#;
        std::fs::create_dir(project.path().join("animations")).unwrap();
        std::fs::write(project.path().join("animations/0000.json"), clip).unwrap();
        let mut raw = serde_json::json!({
            "format": FORMAT, "version": VERSION, "title": "Animated",
            "scene": "scene.json", "tick_nanos": 16_666_667,
            "meshes": {}, "texture_roles": {},
            "animations": {"glb-clip-swing": "animations/0000.json"}
        });
        let write = |value: &serde_json::Value| {
            std::fs::write(
                project.path().join(DESCRIPTOR_NAME),
                serde_json::to_vec(value).unwrap(),
            )
            .unwrap();
        };
        write(&raw);
        let manifest = CreationManifest::load(&root).unwrap();
        let reloaded: CreationManifest =
            serde_json::from_slice(&serde_json::to_vec(&manifest).unwrap()).unwrap();
        assert_eq!(reloaded.animations, manifest.animations);
        manifest.load_session(&root).unwrap();
        let loaded = manifest.load_clips(&root, &LoadedClips::default()).unwrap();
        assert_eq!(
            loaded.get("glb-clip-swing").map(|clip| clip.as_ref()),
            Some(&rot_scene::Clip::decode(clip).unwrap())
        );
        assert_eq!(loaded.cost().encoded_bytes, clip.len() as u64);

        raw["version"] = NO_ANIMATION_VERSION.into();
        raw["sounds"] = serde_json::json!({});
        write(&raw);
        assert!(CreationManifest::load(&root)
            .unwrap_err()
            .contains("Descriptor7 requires animations"));
        raw.as_object_mut().unwrap().remove("animations");
        write(&raw);
        assert!(CreationManifest::load(&root)
            .unwrap()
            .load_session(&root)
            .unwrap_err()
            .contains("Scene22"));

        raw["version"] = VERSION.into();
        raw["animations"] = serde_json::json!({});
        write(&raw);
        assert!(CreationManifest::load(&root)
            .unwrap()
            .load_session(&root)
            .unwrap_err()
            .contains("animation clips differ"));
        raw["animations"] = serde_json::json!({"glb-clip-swing": "animations/0000.json"});
        write(&raw);
        std::fs::write(
            project.path().join("animations/0000.json"),
            br#"{"format":"rot-clip","version":1,"duration":2.0,"tracks":[]}"#,
        )
        .unwrap();
        let error = CreationManifest::load(&root)
            .unwrap()
            .load_clips(&root, &LoadedClips::default())
            .unwrap_err();
        assert!(error.contains("animation clip glb-clip-swing"), "{error}");
    }

    // Protect descriptor interpretation/resource confinement, not the existing
    // scene, OBJ parser or Lua evaluation matrices.
    #[test]
    fn player_icon_rejects_oversize_and_linked_sources() {
        let temp = tempfile::tempdir().unwrap();
        let real = temp.path().join("real");
        std::fs::create_dir(&real).unwrap();
        let source = real.join("icon.png");
        std::fs::write(
            &source,
            b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR\x00\x00\x02\x01\x00\x00\x00\x01",
        )
        .unwrap();
        let root = ResourceRoot::new(temp.path()).unwrap();
        let profile = PlayerWindow {
            icon: Some("real/icon.png".into()),
            ..Default::default()
        };
        assert!(profile.validate().is_ok());
        assert!(profile.validate_project().is_err());
        assert!(profile.read_icon(&root).unwrap_err().contains("512"));

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&real, temp.path().join("Assets")).unwrap();
            let profile = PlayerWindow {
                icon: Some("Assets/icon.png".into()),
                ..profile
            };
            assert!(profile.validate_project().is_ok());
            assert!(profile.read_icon(&root).unwrap_err().contains("symlink"));
        }
    }

    #[test]
    fn player_window_keeps_default_and_strict_optional_values() {
        let default = PlayerWindow::default();
        assert_eq!(default.effective_title("rail"), "Rot Engine | rail");
        assert_eq!(default.effective_size(), DEFAULT_WINDOW_SIZE);
        assert_eq!(default.effective_mode(), PlayerWindowMode::Windowed);
        assert_eq!(default.effective_quality(), PlayerQuality::Default);
        assert_eq!(default.effective_quality().samples(), None);
        assert_eq!(
            default.resolved_quality(),
            rot_scene::quality::ResolvedQuality::default()
        );
        let saves =
            |value| serde_json::from_value::<PlayerWindow>(serde_json::json!({ "saves": value }));
        let versioned = saves(serde_json::json!({"version":3})).unwrap();
        assert_eq!(versioned.saves.version, 3);
        assert!(versioned.validate().is_ok());
        assert_eq!(
            serde_json::to_value(&versioned).unwrap(),
            serde_json::json!({"saves":{"version":3}})
        );
        assert!(saves(serde_json::json!({"version":0}))
            .unwrap()
            .validate()
            .is_err());
        assert!(saves(serde_json::json!({"unknown":1})).is_err());
        let scaled: PlayerWindow =
            serde_json::from_value(serde_json::json!({"render_scale":0.5})).unwrap();
        assert_eq!(scaled.effective_render_scale().get(), 0.5);
        assert_eq!(
            serde_json::to_value(&scaled).unwrap(),
            serde_json::json!({"render_scale":0.5})
        );
        assert_eq!(
            serde_json::to_value(&default).unwrap(),
            serde_json::json!({})
        );
        for mode in ["windowed", "borderless_fullscreen"] {
            let authored = serde_json::json!({"mode":mode});
            let decoded: PlayerWindow = serde_json::from_value(authored.clone()).unwrap();
            assert!(!decoded.is_default());
            assert_eq!(serde_json::to_value(decoded).unwrap(), authored);
        }
        for invalid in [
            r#"{"mode":null}"#,
            r#"{"mode":"exclusive"}"#,
            r#"{"mode":"windowed","mode":"borderless_fullscreen"}"#,
            r#"{"title":null}"#,
            r#"{"title":"a","title":"b"}"#,
            r#"{"initial_size":null}"#,
            r#"{"initial_size":{"width":800,"height":540,"scale":2}}"#,
            r#"{"initial_size":{"width":800.5,"height":540}}"#,
            r#"{"product_version":null}"#,
            r#"{"icon":null}"#,
            r#"{"quality":null}"#,
            r#"{"quality":"ultra"}"#,
            r#"{"render_scale":null}"#,
            r#"{"render_scale":0.4}"#,
            r#"{"render_scale":1.5}"#,
            r#"{"render_scale":"half"}"#,
        ] {
            assert!(
                serde_json::from_str::<PlayerWindow>(invalid).is_err(),
                "{invalid}"
            );
        }
        for invalid in [
            r#"{"title":" title"}"#,
            r#"{"title":"a\nb"}"#,
            r#"{"product_version":" "}"#,
            r#"{"product_version":"1\n2"}"#,
            r#"{"icon":"./icon.png"}"#,
            r#"{"icon":"Assets/../icon.png"}"#,
            r#"{"icon":"C:/icon.png"}"#,
            r#"{"icon":"Assets/Icon.jpg"}"#,
            r#"{"initial_size":{"width":3841,"height":540}}"#,
            r#"{"initial_size":{"width":800,"height":539}}"#,
        ] {
            assert!(
                serde_json::from_str::<PlayerWindow>(invalid)
                    .unwrap()
                    .validate()
                    .is_err(),
                "{invalid}"
            );
        }
        let authored: PlayerWindow = serde_json::from_str(
            r#"{"title":"Night Rail — 夕方","initial_size":{"width":3840,"height":2160}}"#,
        )
        .unwrap();
        assert!(authored.validate().is_ok());
        assert_eq!(authored.effective_size(), MAX_WINDOW_SIZE);
        assert_eq!(authored.effective_title("rail"), "Night Rail — 夕方");
    }

    #[test]
    fn creator_descriptor_roundtrip_and_read_only_boundaries() {
        let directory = tempfile::tempdir().unwrap();
        let scene_path = directory.path().join("scene.json");
        let mut scene = rot_scene::Scene::demo();
        scene.lighting = rot_scene::Lighting::authored_default("sun");
        scene.objects[0].mesh = Some("marker".into());
        let mut session = rot_scene::Session::new(scene).unwrap();
        session.save(&scene_path).unwrap();
        let original = std::fs::read(&scene_path).unwrap();
        std::fs::write(
            directory.path().join("marker.obj"),
            "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
        )
        .unwrap();
        let manifest = CreationManifest {
            format: FORMAT.into(),
            version: NO_AUDIO_VERSION,
            title: "My creation 世界".into(),
            game_name: None,
            input: Default::default(),
            audio: Default::default(),
            physics: Default::default(),
            game_variables: Vec::new(),
            shader_values: Vec::new(),
            player: PlayerWindow::default(),
            scene: "scene.json".into(),
            meshes: [("marker".into(), "marker.obj".into())].into(),
            mesh_normal_policies: [("marker".into(), rot_assets::MeshNormalPolicy::Flat)].into(),
            textures: BTreeMap::new(),
            texture_roles: Some(BTreeMap::new()),
            sounds: None,
            streamed_sounds: BTreeSet::new(),
            cooked_sounds: BTreeMap::new(),
            animations: None,
            tick_millis: None,
            tick_nanos: Some(16_666_667),
            initial_camera: None,
            development: false,
            texture_settings: BTreeMap::new(),
            language_assets: BTreeSet::new(),
            sound_beats: BTreeMap::new(),
            atlas_pages: BTreeMap::new(),
        };
        std::fs::write(
            directory.path().join(DESCRIPTOR_NAME),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        let root = ResourceRoot::new(directory.path()).unwrap();
        let loaded = CreationManifest::load(&root).unwrap();
        assert_eq!(loaded.title, manifest.title);
        assert!(loaded.initial_camera.is_none());
        assert!(serde_json::to_value(&manifest)
            .unwrap()
            .get("initial_camera")
            .is_none());
        assert_eq!(loaded.tick_duration(), Duration::from_nanos(16_666_667));
        // Descriptor5 remains the nanos carrier for Scene12, including disabled
        // components. Earlier descriptor versions cannot relabel this content.
        let mut spatial: serde_json::Value = serde_json::from_slice(&original).unwrap();
        spatial["format_version"] = serde_json::json!(12);
        spatial["scene"]["objects"][0]["collider"] =
            serde_json::to_value(rot_scene::Collider::default()).unwrap();
        std::fs::write(&scene_path, serde_json::to_vec(&spatial).unwrap()).unwrap();
        assert_eq!(
            loaded.load_session(&root).unwrap().scene().objects[0].collider,
            Some(rot_scene::Collider::default())
        );
        let mut old_spatial = manifest.clone();
        old_spatial.version = 4;
        old_spatial.tick_millis = Some(100);
        old_spatial.tick_nanos = None;
        assert!(old_spatial
            .load_session(&root)
            .unwrap_err()
            .contains("Scene12 spatial_queries"));
        let mut state: serde_json::Value = serde_json::from_slice(&original).unwrap();
        state["format_version"] = serde_json::json!(13);
        state["authoring"] = serde_json::json!({"sources":{},"bindings":{
            "application":{"target":{"type":"application"},"source_id":"unfinished",
                "enabled":false,"properties":{},"state_defaults":{
                    "mode":{"type":"text","value":"ready"}}}
        }});
        std::fs::write(&scene_path, serde_json::to_vec(&state).unwrap()).unwrap();
        let state_session = loaded.load_session(&root).unwrap();
        assert_eq!(state_session.authoring().bindings.len(), 1);
        assert_eq!(state_session.scene(), session.scene());
        assert!(old_spatial
            .load_session(&root)
            .unwrap_err()
            .contains("Scene13 runtime_state"));
        state["format_version"] = serde_json::json!(14);
        state["authoring"]["bindings"]["application"]["commands"] =
            serde_json::json!({"restart":{"arguments":{}}});
        std::fs::write(&scene_path, serde_json::to_vec(&state).unwrap()).unwrap();
        assert_eq!(
            loaded
                .load_session(&root)
                .unwrap()
                .binding("application")
                .unwrap()
                .commands
                .len(),
            1
        );
        assert!(old_spatial
            .load_session(&root)
            .unwrap_err()
            .contains("Scene14 lifecycle_commands"));
        state["format_version"] = serde_json::json!(15);
        state["authoring"]["hud"] = serde_json::json!({"enabled":true,"elements":[
            {"id":"instructions","source":{"kind":"static","text":"Creator instructions 世界"}}
        ]});
        std::fs::write(&scene_path, serde_json::to_vec(&state).unwrap()).unwrap();
        let hud_session = loaded.load_session(&root).unwrap();
        assert!(hud_session.authoring().hud.enabled);
        assert_eq!(hud_session.authoring().hud.elements().count(), 1);
        assert_eq!(loaded.version, 5);
        assert!(old_spatial
            .load_session(&root)
            .unwrap_err()
            .contains("Scene15 runtime_hud"));
        state["format_version"] = serde_json::json!(16);
        state["authoring"]["hud"]["elements"][0]["source"] = serde_json::json!({
            "kind":"button","caption":"Restart","command":{
                "binding_id":"application","command_id":"restart","arguments":{}}
        });
        std::fs::write(&scene_path, serde_json::to_vec(&state).unwrap()).unwrap();
        assert!(loaded.load_session(&root).unwrap().authoring().hud.enabled);
        assert!(old_spatial
            .load_session(&root)
            .unwrap_err()
            .contains("Scene16 runtime_hud_controls"));
        let migrated = loaded.load_session(&root).unwrap();
        state["format_version"] = serde_json::json!(17);
        state["authoring"]["hud"] = serde_json::to_value(&migrated.authoring().hud).unwrap();
        state["authoring"]["hud"]["panels"][0]["anchor"] = serde_json::json!("center");
        std::fs::write(&scene_path, serde_json::to_vec(&state).unwrap()).unwrap();
        let panels = loaded.load_session(&root).unwrap();
        assert_eq!(
            panels.authoring().hud.panels[0].anchor,
            rot_scene::hud::HudAnchor::Center
        );
        assert!(old_spatial
            .load_session(&root)
            .unwrap_err()
            .contains("Scene17 runtime_hud_panels"));
        let mut input_scene: serde_json::Value = serde_json::from_slice(&original).unwrap();
        input_scene["format_version"] = serde_json::json!(11);
        std::fs::write(&scene_path, serde_json::to_vec(&input_scene).unwrap()).unwrap();
        loaded.load_session(&root).unwrap();
        assert!(old_spatial
            .load_session(&root)
            .unwrap_err()
            .contains("Scene11 input_actions"));
        std::fs::write(&scene_path, &original).unwrap();
        for version in 1..=4 {
            let mut old = manifest.clone();
            old.version = version;
            old.tick_millis = Some(100);
            old.tick_nanos = None;
            if version < 4 {
                old.texture_roles = None;
            }
            if version < 3 {
                old.mesh_normal_policies.clear();
            }
            old.validate().unwrap();
            assert_eq!(old.tick_duration(), Duration::from_millis(100));
            let mut old_scene: serde_json::Value = serde_json::from_slice(&original).unwrap();
            old_scene["format_version"] = serde_json::json!(if version == 4 { 10 } else { 9 });
            std::fs::write(&scene_path, serde_json::to_vec(&old_scene).unwrap()).unwrap();
            old.load_session(&root).unwrap();
            std::fs::write(&scene_path, &original).unwrap();
            for value in [serde_json::json!(null), serde_json::json!(16_666_667)] {
                let mut raw = serde_json::to_value(&old).unwrap();
                raw["tick_nanos"] = value;
                std::fs::write(
                    directory.path().join(DESCRIPTOR_NAME),
                    serde_json::to_vec(&raw).unwrap(),
                )
                .unwrap();
                assert!(CreationManifest::load(&root).is_err());
            }
        }
        for bad in [
            "millis-null",
            "millis",
            "both",
            "missing",
            "null",
            "fractional",
            "negative",
            "low",
            "high",
        ] {
            let mut raw = serde_json::to_value(&manifest).unwrap();
            match bad {
                "millis-null" => raw["tick_millis"] = serde_json::Value::Null,
                "millis" => {
                    raw.as_object_mut().unwrap().remove("tick_nanos");
                    raw["tick_millis"] = serde_json::json!(100);
                }
                "both" => raw["tick_millis"] = serde_json::json!(100),
                "missing" => {
                    raw.as_object_mut().unwrap().remove("tick_nanos");
                }
                "null" => raw["tick_nanos"] = serde_json::Value::Null,
                "fractional" => raw["tick_nanos"] = serde_json::json!(16_666_667.5),
                "negative" => raw["tick_nanos"] = serde_json::json!(-1),
                "low" => raw["tick_nanos"] = serde_json::json!(999_999),
                _ => raw["tick_nanos"] = serde_json::json!(1_000_000_001),
            }
            std::fs::write(
                directory.path().join(DESCRIPTOR_NAME),
                serde_json::to_vec(&raw).unwrap(),
            )
            .unwrap();
            assert!(CreationManifest::load(&root).is_err(), "{bad}");
        }
        let mut framed = manifest.clone();
        framed.initial_camera = Some(InitialCamera {
            target: [1.0, 2.0, 3.0],
            yaw: 0.25,
            pitch: -0.5,
            distance: 8.0,
            orthographic: true,
        });
        let roundtrip: CreationManifest =
            serde_json::from_slice(&serde_json::to_vec(&framed).unwrap()).unwrap();
        roundtrip.validate().unwrap();
        assert_eq!(roundtrip.initial_camera, framed.initial_camera);
        for distance in [0.0, f32::INFINITY, 1.1e7] {
            framed.initial_camera.as_mut().unwrap().distance = distance;
            assert!(framed.validate().is_err());
        }
        let input = loaded.load_session(&root).unwrap();
        assert_eq!(input.scene().lighting, session.scene().lighting);
        assert!(
            input.path().is_none(),
            "runtime resources confer no save association"
        );
        Content::new(input.scene().clone(), loaded.load_meshes(&root).unwrap()).unwrap();
        assert_eq!(std::fs::read(&scene_path).unwrap(), original);
        // The actual runtime resource path must preserve the frozen import policy.
        std::fs::write(
            directory.path().join("marker.obj"),
            "v 0 0 0\nv 1 0 0\nv 0 1 0\nvn 0 2 0\nf 1//1 2//1 3//1\n",
        )
        .unwrap();
        let mut smooth = manifest.clone();
        smooth.mesh_normal_policies.insert(
            "marker".into(),
            rot_assets::MeshNormalPolicy::AuthoredWhenComplete,
        );
        assert_eq!(
            smooth.load_meshes(&root).unwrap()["marker"].vertices[0].normal,
            [0., 1., 0.]
        );
        let mut legacy = manifest.clone();
        legacy.version = 2;
        legacy.tick_millis = Some(100);
        legacy.tick_nanos = None;
        legacy.mesh_normal_policies.clear();
        legacy.texture_roles = None;
        assert_eq!(
            legacy.load_meshes(&root).unwrap()["marker"].vertices[0].normal,
            [0., 0., 1.]
        );
        for bad in [
            serde_json::json!(null),
            serde_json::json!({}),
            serde_json::json!({"marker":"flat"}),
        ] {
            let mut raw = serde_json::to_value(&legacy).unwrap();
            raw["mesh_normal_policies"] = bad;
            std::fs::write(
                directory.path().join(DESCRIPTOR_NAME),
                serde_json::to_vec(&raw).unwrap(),
            )
            .unwrap();
            assert!(CreationManifest::load(&root)
                .unwrap_err()
                .contains("version 3"));
        }
        smooth.mesh_normal_policies.clear();
        assert!(smooth.validate().is_err());

        for version in 1..=3 {
            let mut old = manifest.clone();
            old.version = version;
            old.tick_millis = Some(100);
            old.tick_nanos = None;
            old.texture_roles = None;
            if version < 3 {
                old.mesh_normal_policies.clear();
            }
            old.validate().unwrap();
            assert!(old
                .load_session(&root)
                .unwrap_err()
                .contains("Scene17 runtime_hud_panels"));
            // Genuine old documents still load through old descriptors.
            let mut old_scene: serde_json::Value = serde_json::from_slice(&original).unwrap();
            old_scene["format_version"] = serde_json::json!(9);
            std::fs::write(&scene_path, serde_json::to_vec(&old_scene).unwrap()).unwrap();
            old.load_session(&root).unwrap();
            std::fs::write(&scene_path, &original).unwrap();
            for roles in [serde_json::json!(null), serde_json::json!({})] {
                let mut raw = serde_json::to_value(&old).unwrap();
                raw["texture_roles"] = roles;
                std::fs::write(
                    directory.path().join(DESCRIPTOR_NAME),
                    serde_json::to_vec(&raw).unwrap(),
                )
                .unwrap();
                assert!(CreationManifest::load(&root)
                    .unwrap_err()
                    .contains("version 4"));
            }
        }
        let mut missing_roles = manifest.clone();
        missing_roles.texture_roles = None;
        assert!(missing_roles.validate().is_err());
        let mut extra_role = manifest.clone();
        extra_role
            .texture_roles
            .as_mut()
            .unwrap()
            .insert("extra".into(), rot_assets::TextureRole::Roughness);
        assert!(extra_role.validate().is_err());
        let mut textured = manifest.clone();
        textured
            .textures
            .insert("roughness".into(), "roughness.png".into());
        assert!(textured.validate().is_err());
        textured
            .texture_roles
            .as_mut()
            .unwrap()
            .insert("roughness".into(), rot_assets::TextureRole::Roughness);
        textured.validate().unwrap();
        // One RGB PNG exercises descriptor-controlled interpretation through the
        // actual read-only resource loader, with no catalog or cache available.
        let png = b"\x89\x50\x4e\x47\x0d\x0a\x1a\x0a\x00\x00\x00\x0d\x49\x48\x44\x52\x00\x00\x00\x01\x00\x00\x00\x01\x08\x02\x00\x00\x00\x90\x77\x53\xde\x00\x00\x00\x0c\x49\x44\x41\x54\x78\x9c\x63\x68\x50\x70\x00\x00\x02\x04\x00\xe1\xa5\xdf\x7f\x0d\x00\x00\x00\x00\x49\x45\x4e\x44\xae\x42\x60\x82";
        std::fs::write(directory.path().join("roughness.png"), png).unwrap();
        let textures = textured.load_textures(&root).unwrap();
        assert_eq!(
            textures["roughness"].role,
            rot_assets::TextureRole::Roughness
        );
        assert_eq!(textures["roughness"].mips[0].bytes, [128]);
        let mut old_color = textured.clone();
        old_color.version = 3;
        old_color.tick_millis = Some(100);
        old_color.tick_nanos = None;
        old_color.texture_roles = None;
        std::fs::write(directory.path().join("legacy-color"), png).unwrap();
        old_color
            .textures
            .insert("roughness".into(), "legacy-color".into());
        assert_eq!(
            old_color.load_textures(&root).unwrap()["roughness"].role,
            rot_assets::TextureRole::BaseColor
        );
        let serialized = serde_json::to_string(&textured).unwrap();
        let duplicate = serialized.replace(
            "\"roughness\":\"roughness_linear\"",
            "\"roughness\":\"roughness_linear\",\"roughness\":\"base_color_srgb\"",
        );
        assert!(serde_json::from_str::<CreationManifest>(&duplicate).is_err());

        // Each loader must reject its crossing resource before reaching a
        // later resource failure. The public admission fixture journeys cover
        // both suffix variants and observe their actual read/decode sequence.
        let mut large_png = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut large_png, 4096, 4096);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&vec![128; 4096 * 4096 * 3])
                .unwrap();
        }
        assert!(large_png.len() <= rot_assets::MAX_TEXTURE_SOURCE_BYTES);
        std::fs::write(directory.path().join("large.png"), large_png).unwrap();
        std::fs::write(directory.path().join("after-budget.png"), b"malformed PNG").unwrap();
        let mut over_textures = manifest.clone();
        over_textures.meshes.clear();
        over_textures.mesh_normal_policies.clear();
        let first_over_texture_budget = rot_assets::MAX_TEXTURE_RESOLVED_BYTES / 89_478_484 + 1;
        over_textures.textures = (1..=first_over_texture_budget)
            .map(|index| (format!("t{index:02}"), "large.png".into()))
            .collect();
        over_textures.textures.insert(
            format!("t{:02}", first_over_texture_budget + 1),
            "after-budget.png".into(),
        );
        over_textures.texture_roles = Some(
            over_textures
                .textures
                .keys()
                .map(|id| (id.clone(), rot_assets::TextureRole::BaseColor))
                .collect(),
        );
        let texture_error = over_textures.load_textures(&root).unwrap_err();

        let large_obj = "v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\n".to_owned()
            + &"f 1/1 2/2 3/3\n".repeat(rot_assets::MAX_TRIANGLES);
        assert!(large_obj.len() <= rot_assets::MAX_SOURCE_BYTES);
        let mesh_bytes = rot_assets::parse_obj(large_obj.as_bytes())
            .unwrap()
            .payload_bytes();
        let budget = rot_assets::MAX_RESOLVED_BYTES;
        let first_over_budget = budget / mesh_bytes + 1;
        let geometry_budget = format!("{} MiB", budget / (1024 * 1024));
        std::fs::write(directory.path().join("large.obj"), large_obj).unwrap();
        let mut over_meshes = manifest.clone();
        over_meshes.textures.clear();
        over_meshes.texture_roles = Some(BTreeMap::new());
        over_meshes.meshes = (1..=first_over_budget)
            .map(|index| (format!("m{index:02}"), "large.obj".into()))
            .collect();
        over_meshes.meshes.insert(
            format!("m{:02}", first_over_budget + 1),
            "after-budget.obj".into(),
        );
        over_meshes.mesh_normal_policies = over_meshes
            .meshes
            .keys()
            .map(|id| (id.clone(), rot_assets::MeshNormalPolicy::Flat))
            .collect();
        let mesh_error = over_meshes.load_meshes(&root).unwrap_err();
        assert!(
            texture_error.contains("512 MiB")
                && texture_error.contains(&format!("t{first_over_texture_budget:02}"))
                && mesh_error.contains(&geometry_budget)
                && mesh_error.contains(&format!("m{first_over_budget:02}")),
            "first-crossing texture error {texture_error:?}; mesh error {mesh_error:?}"
        );
        assert!(!directory.path().join(".rot-assets.json").exists());
        assert!(!directory.path().join(".rot-cache").exists());

        for path in [
            "../outside.json",
            "/outside.json",
            "./scene.json",
            "x/../scene.json",
            "x\\scene.json",
        ] {
            let mut invalid = manifest.clone();
            invalid.scene = path.into();
            assert!(invalid.validate().is_err(), "{path}");
        }
        for tick in [0, 999_999, 1_000_000_001] {
            let mut invalid = manifest.clone();
            invalid.tick_nanos = Some(tick);
            assert!(invalid.validate().is_err());
        }
        let mut invalid = manifest.clone();
        invalid.version = VERSION + 1;
        assert!(invalid.validate().is_err());
        let mut legacy = manifest.clone();
        legacy.version = 1;
        legacy.tick_millis = Some(100);
        legacy.tick_nanos = None;
        legacy.mesh_normal_policies.clear();
        legacy.texture_roles = None;
        legacy
            .validate()
            .expect("old descriptors still read without textures");
        legacy
            .textures
            .insert("base-color".into(), "color.png".into());
        assert!(
            legacy.validate().is_err(),
            "texture resources must not hide under descriptor1"
        );
        legacy.version = NO_AUDIO_VERSION;
        legacy.tick_millis = None;
        legacy.tick_nanos = manifest.tick_nanos;
        legacy.mesh_normal_policies = manifest.mesh_normal_policies.clone();
        legacy.texture_roles =
            Some([("base-color".into(), rot_assets::TextureRole::BaseColor)].into());
        legacy.validate().unwrap();
        let json = serde_json::to_string(&manifest).unwrap();
        let duplicate = json.replace(
            "\"marker\":\"marker.obj\"",
            "\"marker\":\"marker.obj\",\"marker\":\"other.obj\"",
        );
        assert!(serde_json::from_str::<CreationManifest>(&duplicate).is_err());
        let unknown = json.trim_end_matches('}').to_owned() + ",\"unknown\":true}";
        assert!(serde_json::from_str::<CreationManifest>(&unknown).is_err());
        #[cfg(unix)]
        {
            let outside = tempfile::tempdir().unwrap();
            std::fs::write(outside.path().join("escape.obj"), b"not a mesh").unwrap();
            std::os::unix::fs::symlink(
                outside.path().join("escape.obj"),
                directory.path().join("alias.obj"),
            )
            .unwrap();
            let mut escape = manifest;
            escape.meshes.insert("marker".into(), "alias.obj".into());
            assert!(escape.load_meshes(&root).is_err());
        }
    }
}
