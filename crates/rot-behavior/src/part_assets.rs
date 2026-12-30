//! What only World Parts use, held while they are in the game.
//!
//! The runtime does not know where a part's assets are. Its host gives the
//! engine a [`PartAssets`], which reads them on the thread that makes the
//! part ready. Meshes and clips a tick reads, so the runtime takes them in
//! before the tick that places the part and drops them when it has left. The
//! rest is the host's: it asks after each tick what to hold with
//! [`crate::Runtime::world_part_content`].
use std::any::Any;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::{Clips, CollisionMeshes};

/// The files a set of assets is in, by asset ID.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AssetFiles {
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub meshes: BTreeSet<String>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub textures: BTreeSet<String>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub sounds: BTreeSet<String>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub clips: BTreeSet<String>,
}

impl AssetFiles {
    pub fn is_empty(&self) -> bool {
        let ids = [&self.meshes, &self.textures, &self.sounds, &self.clips];
        ids.iter().all(|ids| ids.is_empty())
    }

    pub fn ids(&self) -> impl Iterator<Item = &String> {
        let drawn = self.meshes.iter().chain(&self.textures);
        drawn.chain(&self.sounds).chain(&self.clips)
    }

    /// Those that `other` does not have.
    pub fn without(&self, other: &Self) -> Self {
        Self {
            meshes: &self.meshes - &other.meshes,
            textures: &self.textures - &other.textures,
            sounds: &self.sounds - &other.sounds,
            clips: &self.clips - &other.clips,
        }
    }

    /// Those that `other` has too.
    pub fn within(&self, other: &Self) -> Self {
        Self {
            meshes: &self.meshes & &other.meshes,
            textures: &self.textures & &other.textures,
            sounds: &self.sounds & &other.sounds,
            clips: &self.clips & &other.clips,
        }
    }

    pub fn extend(&mut self, other: &Self) {
        self.meshes.extend(other.meshes.iter().cloned());
        self.textures.extend(other.textures.iter().cloned());
        self.sounds.extend(other.sounds.iter().cloned());
        self.clips.extend(other.clips.iter().cloned());
    }
}

/// What a host read for one part, dropped when the part leaves.
#[derive(Default)]
pub struct PartContent {
    pub meshes: BTreeMap<String, Arc<rot_assets::Mesh>>,
    pub clips: Clips,
    /// The files it was read from.
    pub files: AssetFiles,
    /// Bytes in memory, pictures and samples too.
    pub bytes: u64,
    /// What no tick reads, such as pictures and samples.
    pub host: Option<Arc<dyn Any + Send + Sync>>,
}

impl std::fmt::Debug for PartContent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (meshes, clips) = (self.meshes.len(), self.clips.len());
        write!(f, "PartContent({meshes} meshes, {clips} clips)")
    }
}

/// Reads what a part uses and the rest of the game does not.
pub trait PartAssets: Send + Sync {
    /// Read it for the scene file `scene`. Called on another thread, before
    /// the tick that places the part. A part whose content cannot be read is
    /// left out with `Err` as the reason. The same scene has the same content
    /// each time, as ticks read it.
    fn load(&self, scene: &str) -> Result<Arc<PartContent>, String>;
}

impl crate::Engine {
    /// Read the content of the World Parts of every later scene with
    /// `assets`. The meshes and clips the engine was given stay in the game
    /// at all times.
    pub fn set_part_assets(&mut self, assets: Option<Arc<dyn PartAssets>>) {
        self.part_assets = assets;
    }
}

/// Add the meshes and clips of `content` that are not there.
pub(crate) fn add(content: &PartContent, meshes: &mut CollisionMeshes, clips: &mut Arc<Clips>) {
    if content.meshes.keys().any(|id| !meshes.contains_key(id)) {
        let held = Arc::make_mut(meshes);
        for (id, mesh) in &content.meshes {
            held.entry(id.clone()).or_insert_with(|| Arc::clone(mesh));
        }
    }
    if content.clips.keys().any(|id| !clips.contains_key(id)) {
        let held = Arc::make_mut(clips);
        for (id, clip) in &content.clips {
            held.entry(id.clone()).or_insert_with(|| Arc::clone(clip));
        }
    }
}

/// The meshes and clips a run holds, and what of them it has at all times
/// once a part added to them.
#[derive(Clone, Debug, Default)]
pub(crate) struct HeldAssets {
    always: Option<(CollisionMeshes, Arc<Clips>)>,
}

impl HeldAssets {
    /// Add `content` to what the run holds.
    pub(crate) fn take_in(
        &mut self,
        content: &PartContent,
        meshes: &mut CollisionMeshes,
        clips: &mut Arc<Clips>,
    ) {
        if content.meshes.is_empty() && content.clips.is_empty() {
            return;
        }
        self.always
            .get_or_insert_with(|| (Arc::clone(meshes), Arc::clone(clips)));
        add(content, meshes, clips);
    }

    /// Drop what is not there at all times, in none of `parts` and named by
    /// no object of `scene`: one that stayed when its part left keeps its
    /// own.
    pub(crate) fn let_go<'a>(
        &mut self,
        parts: impl Iterator<Item = &'a Arc<PartContent>>,
        scene: &rot_scene::component_scene::ComponentScene,
        meshes: &mut CollisionMeshes,
        clips: &mut Arc<Clips>,
    ) {
        let Some((all_meshes, all_clips)) = &self.always else {
            return;
        };
        let parts: Vec<_> = parts.collect();
        let mesh_stays = |id: &String| {
            all_meshes.contains_key(id) || parts.iter().any(|part| part.meshes.contains_key(id))
        };
        let clip_stays = |id: &String| {
            all_clips.contains_key(id) || parts.iter().any(|part| part.clips.contains_key(id))
        };
        if !meshes.keys().all(mesh_stays) {
            let named = named_meshes(scene);
            Arc::make_mut(meshes).retain(|id, _| mesh_stays(id) || named.contains(id.as_str()));
        }
        if !clips.keys().all(clip_stays) {
            let named = scene.object_animation_clip_ids();
            Arc::make_mut(clips).retain(|id, _| clip_stays(id) || named.contains(id.as_str()));
        }
        if meshes.len() == all_meshes.len() && clips.len() == all_clips.len() {
            self.always = None;
        }
    }
}

/// The imported meshes the objects of a scene name.
fn named_meshes(
    scene: &rot_scene::component_scene::ComponentScene,
) -> std::collections::HashSet<&str> {
    use rot_scene::component_scene::{Component, Geometry};
    let mut named = std::collections::HashSet::new();
    for component in scene.objects.iter().flat_map(|object| &object.components) {
        if let Some((geometry, _, levels)) = component.kind.render_geometry() {
            let all = std::iter::once(geometry).chain(levels.iter().map(|level| &level.geometry));
            named.extend(all.filter_map(|geometry| match geometry {
                Geometry::Imported { asset } => Some(asset.as_str()),
                _ => None,
            }));
        }
        if let Component::SpriteRenderer(sprite) = &component.kind {
            named.extend(sprite.rig.as_deref());
        }
    }
    named
}
