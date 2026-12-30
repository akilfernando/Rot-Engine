//! What a built game holds for the World Parts that are in it, and for the
//! assets loaded by address.
use super::PlayerApp;
use rot_app::audio::Sounds;
use rot_app::creation::{AddressedGame, DrawDependencies, PartFiles, PartMedia};
use rot_app::{Content, MeshMap, TextureMap};
use rot_behavior::addressed::Addressed;
use rot_behavior::part_assets::{AssetFiles, PartAssets, PartContent};
use rot_behavior::{PreparedComponentScene, Runtime, SoundBeats, SoundDurations};
use std::collections::BTreeSet;
use std::sync::Arc;

#[derive(Default)]
pub(super) struct HeldParts {
    reader: Option<Arc<PartFiles>>,
    /// The game's addressed assets, if it has any.
    addressed: Option<Arc<AddressedGame>>,
    /// Every texture that comes and goes.
    on_demand: Arc<BTreeSet<String>>,
    /// The meshes and textures the scene has at all times.
    meshes: MeshMap,
    textures: TextureMap,
    /// The sounds of the parts in the game, and those an object that stayed
    /// names.
    sounds: Sounds,
    held: Vec<Arc<PartContent>>,
}

impl HeldParts {
    /// What reads a part's assets while the part is made ready.
    pub(super) fn reader(&self) -> Option<Arc<dyn PartAssets>> {
        let reader = self.reader.clone()?;
        Some(reader)
    }

    pub(super) fn addressed(&self) -> Option<Arc<AddressedGame>> {
        self.addressed.clone()
    }

    /// Whether anything comes and goes while a scene runs.
    fn is_used(&self) -> bool {
        self.reader.is_some() || self.addressed.is_some()
    }

    /// Draw what `runtime` committed, with the assets of the parts that are
    /// in the game and those loaded by address. The others are let go; an
    /// object that stayed when its part left keeps its own. Returns whether
    /// other sounds are held now.
    pub(super) fn show(
        &mut self,
        content: &mut Content,
        runtime: &Runtime,
    ) -> Result<bool, String> {
        content.set_behavior_draw_frame(runtime.draw_frame());
        if !self.is_used() {
            return Ok(false);
        }
        let same = |(a, b): (&Arc<PartContent>, &Arc<PartContent>)| Arc::ptr_eq(a, b);
        if runtime.held_content().count() == self.held.len()
            && (runtime.held_content().zip(&self.held)).all(same)
        {
            return Ok(false);
        }
        let held: Vec<_> = runtime.held_content().cloned().collect();
        let mut textures = self.textures.clone();
        let mut sounds = Sounds::new();
        for part in held.iter().filter_map(|part| PartMedia::of(part)) {
            let of_part = part.textures.iter();
            textures.extend(of_part.map(|(id, texture)| (id.clone(), texture.clone())));
            let of_part = part.sounds.iter();
            sounds.extend(of_part.map(|(id, sound)| (id.clone(), sound.clone())));
        }
        let before = content.loaded_textures();
        if before.keys().any(|id| !textures.contains_key(id)) {
            let drawn = DrawDependencies::from_scene(content.scene())?;
            let named = match runtime.component_scene() {
                Some(scene) => DrawDependencies::from_running(scene)?.texture_roles,
                None => Default::default(),
            };
            for id in drawn.texture_roles.keys().chain(named.keys()) {
                if let (false, Some(texture)) = (textures.contains_key(id), before.get(id)) {
                    textures.insert(id.clone(), texture.clone());
                }
            }
        }
        if self.sounds.keys().any(|id| !sounds.contains_key(id)) {
            let named = runtime.component_scene();
            let named = named.map(|scene| scene.object_sound_references().assets);
            for id in named.into_iter().flatten() {
                if let (false, Some(sound)) = (sounds.contains_key(&id), self.sounds.get(&id)) {
                    sounds.insert(id, sound.clone());
                }
            }
        }
        // A tick reads meshes, so the runtime holds them, by the same rule.
        if let Some(meshes) = runtime.meshes() {
            content.set_meshes(meshes.as_ref().clone());
        }
        content.set_textures(textures, &self.on_demand);
        let changed = !sounds.keys().eq(self.sounds.keys());
        self.sounds = sounds;
        self.held = held;
        Ok(changed)
    }
}

impl PlayerApp {
    /// Read what only World Parts use with `reader`. The content, the sounds
    /// and the clips hold all else.
    pub fn set_part_files(&mut self, reader: Option<Arc<PartFiles>>) {
        self.hold(reader, self.parts.addressed());
    }

    /// Let scripts load the assets of `game` by address. The content, the
    /// sounds and the clips hold what the scene has at all times.
    pub fn set_addressed(&mut self, game: Option<Arc<AddressedGame>>) -> Result<(), String> {
        if let Some(game) = &game {
            let scene = Arc::new(self.prepared.own_scene());
            self.prepared =
                PreparedComponentScene::with_addressed(scene, 0, Some(game.all()), None)
                    .map_err(|error| error.to_string())?;
            let frame = self.prepared.initial_frame();
            self.content.set_behavior_draw_frame(frame);
        }
        self.hold(self.parts.reader.clone(), game);
        Ok(())
    }

    pub(super) fn hold(
        &mut self,
        reader: Option<Arc<PartFiles>>,
        addressed: Option<Arc<AddressedGame>>,
    ) {
        self.parts = HeldParts::default();
        if reader.is_none() && addressed.is_none() {
            return;
        }
        let mut on_demand = reader
            .as_ref()
            .map(|parts| parts.textures())
            .unwrap_or_default();
        if let Some(game) = &addressed {
            on_demand.extend(game.textures().iter().cloned());
        }
        self.parts = HeldParts {
            on_demand: Arc::new(on_demand),
            meshes: self.content.meshes().clone(),
            textures: self.content.loaded_textures().clone(),
            reader,
            addressed,
            ..HeldParts::default()
        };
    }

    /// The addressed assets as this scene loads them: without the files it
    /// has at all times.
    pub(super) fn addressed_assets(&self) -> Option<Arc<Addressed>> {
        let game = self.parts.addressed.as_ref()?;
        Some(game.for_scene(AssetFiles {
            meshes: self.parts.meshes.keys().cloned().collect(),
            textures: self.parts.textures.keys().cloned().collect(),
            sounds: self.sounds.keys().cloned().collect(),
            clips: self.clips.clips().into_keys().collect(),
        }))
    }

    /// The meshes a run starts with.
    pub(super) fn starting_meshes(&self) -> MeshMap {
        match self.parts.is_used() {
            true => self.parts.meshes.clone(),
            false => self.content.meshes().clone(),
        }
    }

    /// The sounds in memory: the scene's and those of its parts.
    pub(super) fn held_sounds(&self) -> Sounds {
        let mut sounds = self.recorded_sounds(self.parts.sounds.clone());
        let own = self.sounds.iter();
        sounds.extend(own.map(|(id, sound)| (id.clone(), sound.clone())));
        sounds
    }

    /// How long every sound is and its beat, also those not in memory.
    pub(super) fn sound_facts(&self) -> (SoundDurations, SoundBeats) {
        let mut durations = rot_app::audio::sound_durations(&self.sounds);
        let mut beats = rot_app::audio::sound_beats(&self.sounds);
        if let Some(heard) = self.parts.reader.as_ref().and_then(|parts| parts.heard()) {
            durations.extend(heard.0.clone());
            beats.extend(heard.1.clone());
        }
        if let Some((seconds, on)) = self.parts.addressed.as_ref().map(|game| game.heard()) {
            durations.extend(seconds.clone());
            beats.extend(on.clone());
        }
        (durations, beats)
    }
}

#[cfg(test)]
#[path = "held_parts_tests.rs"]
mod tests;
