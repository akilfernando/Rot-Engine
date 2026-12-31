//! What only the World Parts of a build use: their meshes, textures, sounds
//! and clips. They are read when a part comes near, and let go when nothing
//! in the game uses them.
use super::{ComponentScene, CreationManifest, LoadedClips};
use crate::{audio::Sounds, MeshMap, ResourceRoot, TextureMap};
use rot_assets::{Mesh, ResolvedSound, Texture};
use rot_behavior::part_assets::{AssetFiles, PartAssets, PartContent};
use rot_behavior::{SoundBeats, SoundDurations};
use rot_scene::asset_needs::files_of_scene;
use rot_scene::component_scene::{part_only_files, scene_part_key};
use rot_scene::Clip;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

/// What is in memory now, so that its users share it.
struct Shared<T>(Mutex<BTreeMap<String, Weak<T>>>);

impl<T> Default for Shared<T> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<T> Shared<T> {
    fn get(
        &self,
        id: &str,
        read: impl FnOnce(&str) -> Result<Arc<T>, String>,
    ) -> Result<(String, Arc<T>), String> {
        let held = || self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let first = held().get(id).and_then(Weak::upgrade);
        if let Some(first) = first {
            return Ok((id.to_owned(), first));
        }
        let asset = read(id)?;
        // Another may have read it meanwhile: both use the first one.
        let mut held = held();
        let first = held.get(id).and_then(Weak::upgrade).unwrap_or(asset);
        held.insert(id.to_owned(), Arc::downgrade(&first));
        Ok((id.to_owned(), first))
    }
}

/// Reads files of a build when they are needed. A file that is in memory is
/// not read again.
pub(super) struct FileReader {
    root: ResourceRoot,
    manifest: CreationManifest,
    meshes: Shared<Mesh>,
    textures: Shared<Texture>,
    sounds: Shared<ResolvedSound>,
    clips: Shared<Clip>,
}

impl FileReader {
    pub(super) fn new(root: ResourceRoot, manifest: CreationManifest) -> Self {
        Self {
            root,
            manifest,
            meshes: Shared::default(),
            textures: Shared::default(),
            sounds: Shared::default(),
            clips: Shared::default(),
        }
    }

    pub(super) fn read(&self, files: &AssetFiles) -> Result<PartContent, String> {
        let (manifest, root) = (&self.manifest, &self.root);
        let meshes = files.meshes.iter().map(|id| {
            self.meshes.get(id, |id| {
                let mesh = manifest.load_mesh(root, id)?;
                rot_assets::validate_mesh(&mesh).map_err(|error| format!("mesh {id}: {error}"))?;
                Ok(mesh)
            })
        });
        let textures = files.textures.iter().map(|id| {
            self.textures.get(id, |id| {
                let texture = manifest.load_texture(root, id)?;
                rot_assets::validate_texture(&texture)
                    .map_err(|error| format!("texture {id}: {error}"))?;
                Ok(texture)
            })
        });
        let sounds = files.sounds.iter();
        let sounds = sounds.map(|id| self.sounds.get(id, |id| manifest.load_sound(root, id)));
        let clips = files.clips.iter();
        let clips = clips.map(|id| self.clips.get(id, |id| manifest.load_clip(root, id)));
        let meshes = meshes.collect::<Result<_, String>>()?;
        let clips = clips.collect::<Result<_, String>>()?;
        let media = PartMedia {
            textures: textures.collect::<Result<_, String>>()?,
            sounds: sounds.collect::<Result<_, String>>()?,
        };
        Ok(media.with(files.clone(), meshes, clips))
    }
}

/// Reads what only World Parts use from a build.
pub struct PartFiles {
    files: FileReader,
    /// By scene file.
    own: BTreeMap<String, AssetFiles>,
    /// How long the sounds of all parts are, and their beats. A tick reads
    /// both, so they are known from the start.
    heard: OnceLock<(SoundDurations, SoundBeats)>,
}

impl std::fmt::Debug for PartFiles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("PartFiles").field(&self.own).finish()
    }
}

/// What a part draws and plays: the player's own part of its content.
#[derive(Default)]
pub struct PartMedia {
    pub textures: TextureMap,
    pub sounds: Sounds,
}

impl PartMedia {
    /// The content of `files`, with the size it has in memory.
    pub fn with(
        self,
        files: AssetFiles,
        meshes: BTreeMap<String, Arc<Mesh>>,
        clips: rot_behavior::Clips,
    ) -> PartContent {
        let bytes = meshes.values().map(|mesh| mesh.payload_bytes());
        let bytes = bytes.chain(
            self.textures
                .values()
                .map(|texture| texture.payload_bytes()),
        );
        let bytes = bytes.chain(self.sounds.values().map(|sound| sound.payload_bytes()));
        PartContent {
            bytes: bytes.map(|bytes| bytes as u64).sum(),
            files,
            meshes,
            clips,
            host: Some(Arc::new(self)),
        }
    }

    /// What [`PartFiles`] read into `content`.
    pub fn of(content: &PartContent) -> Option<&Self> {
        content.host.as_ref()?.downcast_ref()
    }

    /// The files that `content` holds itself. It may name others that the
    /// scene has at all times.
    pub fn files_in(content: &PartContent) -> AssetFiles {
        let mut files = AssetFiles {
            meshes: content.meshes.keys().cloned().collect(),
            clips: content.clips.keys().cloned().collect(),
            ..AssetFiles::default()
        };
        if let Some(media) = Self::of(content) {
            files.textures.extend(media.textures.keys().cloned());
            files.sounds.extend(media.sounds.keys().cloned());
        }
        files
    }
}

/// Whether `id` is among the assets `of` that only World Parts use.
fn owned(parts: Option<&PartFiles>, of: fn(&AssetFiles) -> &BTreeSet<String>, id: &str) -> bool {
    parts.is_some_and(|parts| parts.own.values().any(|own| of(own).contains(id)))
}

impl CreationManifest {
    /// What reads the assets that only the World Parts of `scene` use, or
    /// `None` when there are none. The `load_*_without` functions leave
    /// those out.
    pub fn part_files(
        &self,
        root: &ResourceRoot,
        scene: &ComponentScene,
    ) -> Result<Option<Arc<PartFiles>>, String> {
        let files = part_only_files(scene);
        if files.is_empty() {
            return Ok(None);
        }
        self.validate()?;
        let mut rest = scene.clone();
        for file in &files {
            rest.runtime_prefabs.remove(&scene_part_key(file));
        }
        let kept = files_of_scene(&rest);
        // A picture of an atlas page is laid out with the page.
        let packed = |id: &String| {
            let mut pages = self.atlas_pages.values();
            pages.any(|page| page.sprites.contains_key(id))
        };
        // Another language may stand in for something else with it.
        let spoken = |id: &String| self.language_assets.contains(id);
        let sounds = self.sounds.as_ref();
        let clips = self.animations.as_ref();
        let mut own = BTreeMap::new();
        for file in files {
            let Some(part) = scene.runtime_prefabs.get(&scene_part_key(&file)) else {
                continue;
            };
            let mut uses = files_of_scene(part.scene());
            uses.meshes
                .retain(|id| self.meshes.contains_key(id) && !kept.meshes.contains(id));
            uses.textures.retain(|id| {
                let listed = self.textures.contains_key(id);
                listed && !spoken(id) && !kept.textures.contains(id) && !packed(id)
            });
            uses.sounds.retain(|id| {
                let listed = sounds.is_some_and(|sounds| sounds.contains_key(id));
                listed && !spoken(id) && !kept.sounds.contains(id)
            });
            uses.clips.retain(|id| {
                let listed = clips.is_some_and(|clips| clips.contains_key(id));
                listed && !kept.clips.contains(id)
            });
            own.insert(file, uses);
        }
        if own.values().all(AssetFiles::is_empty) {
            return Ok(None);
        }
        Ok(Some(Arc::new(PartFiles {
            files: FileReader::new(root.clone(), self.clone()),
            own,
            heard: OnceLock::new(),
        })))
    }

    pub fn load_meshes_without(
        &self,
        root: &ResourceRoot,
        parts: Option<&PartFiles>,
    ) -> Result<MeshMap, String> {
        self.validate()?;
        self.load_mesh_files(root, |id| !owned(parts, |own| &own.meshes, id))
    }

    pub fn load_textures_without(
        &self,
        root: &ResourceRoot,
        parts: Option<&PartFiles>,
    ) -> Result<TextureMap, String> {
        self.validate()?;
        self.load_texture_files(root, |id| !owned(parts, |own| &own.textures, id))
    }

    /// The sounds of parts are read too, to learn how long they are, and
    /// dropped one by one.
    pub fn load_sounds_without(
        &self,
        root: &ResourceRoot,
        parts: Option<&PartFiles>,
    ) -> Result<Sounds, String> {
        self.validate()?;
        let of_parts = |id: &str| owned(parts, |own| &own.sounds, id);
        let sounds = self.load_sound_files(root, |id| !of_parts(id))?;
        if let Some(parts) = parts {
            let mut heard = (SoundDurations::new(), SoundBeats::new());
            let all = self.sounds.iter().flat_map(BTreeMap::keys);
            for id in all.filter(|id| of_parts(id)) {
                let sound = self.load_sound(root, id)?;
                heard.0.insert(id.clone(), sound.duration_seconds());
                heard.1.extend(sound.beat().map(|beat| (id.clone(), beat)));
            }
            let _ = parts.heard.set(heard);
        }
        Ok(sounds)
    }

    pub fn load_clips_without(
        &self,
        root: &ResourceRoot,
        previous: &LoadedClips,
        parts: Option<&PartFiles>,
    ) -> Result<LoadedClips, String> {
        self.validate()?;
        self.load_clip_files(root, previous, |id| !owned(parts, |own| &own.clips, id))
    }
}

impl PartFiles {
    /// Every texture that comes and goes with a part.
    pub fn textures(&self) -> BTreeSet<String> {
        let own = self.own.values().flat_map(|own| &own.textures);
        own.cloned().collect()
    }

    /// How long the sounds of all parts are, and their beats, once
    /// [`CreationManifest::load_sounds_without`] has read them.
    pub fn heard(&self) -> Option<&(SoundDurations, SoundBeats)> {
        self.heard.get()
    }
}

impl PartAssets for PartFiles {
    fn load(&self, scene: &str) -> Result<Arc<PartContent>, String> {
        let Some(own) = self.own.get(scene) else {
            return Ok(Arc::default());
        };
        self.files.read(own).map(Arc::new)
    }
}
