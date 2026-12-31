//! The addressed assets of a build: `addressed/list.json` names them, and
//! the files beside it are those that no scene of the build holds.
use super::part_files::{FileReader, PartMedia};
use super::{ComponentScene, CreationManifest, RuntimeScene, SceneSnapshot};
use crate::ResourceRoot;
use rot_assets::address_key;
use rot_behavior::addressed::{Addressed, AddressedAsset, AddressedFiles};
use rot_behavior::part_assets::{AssetFiles, PartContent};
use rot_behavior::{SoundBeats, SoundDurations};
use rot_scene::asset_needs::Languages;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// The folder of a build with what only addresses bring.
pub const ADDRESSED_DIRECTORY: &str = "addressed";
pub const ADDRESSED_LIST: &str = "addressed/list.json";
pub const ADDRESSED_DOCUMENTS: &str = "addressed/documents.rotscene";
const VERSION: u32 = 1;
const MAX_LIST_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AddressedList {
    version: u32,
    pub assets: Vec<AddressedAsset>,
    /// Why an address cannot be loaded, by its key. A finished build has
    /// none; the editor's Play makes one for more players and may.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub problems: BTreeMap<String, String>,
    /// How long each sound is, which a tick reads before the sound is loaded.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sound_seconds: BTreeMap<String, f64>,
    /// By picture or sound, those that other languages have in its place.
    #[serde(default, skip_serializing_if = "Languages::is_empty")]
    pub languages: Languages,
    /// Where the files are. The scene holds the documents: prefabs,
    /// materials and Animation Clips.
    pub resources: CreationManifest,
}

impl AddressedList {
    pub fn new(
        assets: Vec<AddressedAsset>,
        problems: BTreeMap<String, String>,
        resources: CreationManifest,
    ) -> Self {
        Self {
            version: VERSION,
            assets,
            problems,
            sound_seconds: BTreeMap::new(),
            languages: Languages::new(),
            resources,
        }
    }

    /// `None` for a build of a project without addresses.
    pub fn load(root: &ResourceRoot) -> Result<Option<Self>, String> {
        let bytes = root.read_optional(ADDRESSED_LIST, MAX_LIST_BYTES)?;
        bytes.map(|bytes| Self::from_bytes(&bytes)).transpose()
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        let list: Self = serde_json::from_slice(bytes)
            .map_err(|error| format!("Invalid {ADDRESSED_LIST}: {error}"))?;
        list.validate()
            .map_err(|error| format!("Invalid {ADDRESSED_LIST}: {error}"))?;
        Ok(list)
    }

    fn validate(&self) -> Result<(), String> {
        if self.version != VERSION {
            return Err(format!("unsupported version {}", self.version));
        }
        self.resources.validate()?;
        let resources = &self.resources;
        let mut keys = BTreeSet::new();
        for asset in &self.assets {
            if !keys.insert(address_key(&asset.address)) {
                return Err(format!("{:?} is there twice", asset.address));
            }
            let listed = |ids: &BTreeSet<String>, map: Option<&BTreeMap<String, String>>| {
                (ids.iter()).all(|id| map.is_some_and(|map| map.contains_key(id)))
            };
            if !listed(&asset.files.meshes, Some(&resources.meshes))
                || !listed(&asset.files.textures, Some(&resources.textures))
                || !listed(&asset.files.sounds, resources.sounds.as_ref())
                || !listed(&asset.files.clips, resources.animations.as_ref())
            {
                return Err(format!(
                    "{:?} uses a file that is not listed",
                    asset.address
                ));
            }
        }
        Ok(())
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>, String> {
        self.validate()?;
        let bytes = serde_json::to_vec_pretty(self).map_err(|error| error.to_string())?;
        if bytes.len() > MAX_LIST_BYTES {
            return Err("The project has too many addresses for one build.".into());
        }
        Ok(bytes)
    }

    /// The scene that holds the documents.
    pub fn load_documents(&self, root: &ResourceRoot) -> Result<Box<ComponentScene>, String> {
        match self.resources.load_snapshot(root)? {
            SceneSnapshot::Components(scene) => {
                RuntimeScene::from_components(scene).map(RuntimeScene::into_scene)
            }
            SceneSnapshot::Legacy(_) => Err(format!("Invalid {ADDRESSED_DOCUMENTS}")),
        }
    }

    /// Read every file once, one asset at a time, as the game will. Notes
    /// how long the sounds are.
    pub fn check_files(&mut self, root: &ResourceRoot) -> Result<(), String> {
        let reader = FileReader::new(root.clone(), self.resources.clone());
        let mut seen = AssetFiles::default();
        for asset in &self.assets {
            let new = asset.files.without(&seen);
            let content = reader
                .read(&new)
                .map_err(|error| format!("{}: {error}", asset.address))?;
            for (id, sound) in PartMedia::of(&content)
                .iter()
                .flat_map(|media| &media.sounds)
            {
                let seconds = sound.duration_seconds();
                self.sound_seconds.insert(id.clone(), seconds);
            }
            seen.extend(&new);
        }
        Ok(())
    }

    /// The files under [`ADDRESSED_DIRECTORY`] that `asset` uses.
    pub fn only_by_address<'a>(
        &'a self,
        asset: &'a AddressedAsset,
    ) -> impl Iterator<Item = &'a str> {
        let resources = &self.resources;
        let maps = [
            (&asset.files.meshes, Some(&resources.meshes)),
            (&asset.files.textures, Some(&resources.textures)),
            (&asset.files.sounds, resources.sounds.as_ref()),
            (&asset.files.clips, resources.animations.as_ref()),
        ];
        let paths = maps
            .into_iter()
            .flat_map(|(ids, map)| ids.iter().filter_map(move |id| map?.get(id)));
        let own = |path: &&str| {
            let rest = path.strip_prefix(ADDRESSED_DIRECTORY);
            rest.is_some_and(|rest| rest.starts_with('/'))
        };
        paths.map(String::as_str).filter(own)
    }
}

/// The addressed assets of a running build. Every scene of the game uses the
/// same one, so what two scenes load is in memory once.
pub struct AddressedGame {
    all: Addressed,
    files: Arc<FileReader>,
    textures: BTreeSet<String>,
    heard: (SoundDurations, SoundBeats),
}

impl AddressedGame {
    /// `None` for a build of a project without addresses.
    pub fn load(root: &ResourceRoot) -> Result<Option<Arc<Self>>, String> {
        let Some(list) = AddressedList::load(root)? else {
            return Ok(None);
        };
        let documents = Arc::from(list.load_documents(root)?);
        let textures = list.resources.textures.keys().cloned().collect();
        let beats = list.resources.sound_beats.clone();
        let files = Arc::new(FileReader::new(root.clone(), list.resources));
        let view = SceneFiles {
            files: Arc::clone(&files),
            own: AssetFiles::default(),
        };
        let all = Addressed::new(list.assets, list.problems, documents, Arc::new(view));
        Ok(Some(Arc::new(Self {
            all: all.with_languages(list.languages),
            files,
            textures,
            heard: (list.sound_seconds, beats),
        })))
    }

    pub fn all(&self) -> &Addressed {
        &self.all
    }

    /// For a scene that has the files `own` at all times.
    pub fn for_scene(&self, own: AssetFiles) -> Arc<Addressed> {
        let files = Arc::clone(&self.files);
        Arc::new(self.all.with_files(Arc::new(SceneFiles { files, own })))
    }

    /// Every texture that a load can bring.
    pub fn textures(&self) -> &BTreeSet<String> {
        &self.textures
    }

    /// How long the sounds are, and their beats, loaded or not.
    pub fn heard(&self) -> &(SoundDurations, SoundBeats) {
        &self.heard
    }
}

/// Reads for a scene that has the files `own` itself. Those are not read
/// again, and the content names them with the rest.
struct SceneFiles {
    files: Arc<FileReader>,
    own: AssetFiles,
}

impl AddressedFiles for SceneFiles {
    fn load(&self, files: &AssetFiles) -> Result<Arc<PartContent>, String> {
        let mut content = self.files.read(&files.without(&self.own))?;
        content.files.clone_from(files);
        Ok(Arc::new(content))
    }
}
