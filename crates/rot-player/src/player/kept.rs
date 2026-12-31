//! Kept objects (`host.keep`, Keep Across Scenes) joining a destination the
//! player prepared: the objects merge into its scene, and the meshes,
//! textures, sounds and clips they use come from the running scene when the
//! destination's package lacks them.
use super::{PlayerApp, StartTarget};
use rot_app::creation::{DrawDependencies, PartMedia, RuntimeScene};
use rot_app::Content;
use rot_behavior::part_assets::AssetFiles;
use rot_behavior::{KeptArrival, KeptObjects, PreparedComponentScene};
use std::sync::Arc;

impl PlayerApp {
    /// Merge `kept` into a prepared destination. An error is a refusal: the
    /// running scene goes on.
    pub(super) fn carry_kept(
        &self,
        kept: &KeptObjects,
        target: &mut StartTarget,
    ) -> Result<KeptArrival, String> {
        let mut scene = target.prepared.own_scene();
        let arrival = kept.carry_into(&mut scene)?;
        let addressed = self.parts.addressed();
        let addressed = addressed.as_ref().map(|game| game.all());
        let prepared =
            PreparedComponentScene::with_addressed(Arc::new(scene), 0, addressed, Some(&arrival))
                .map_err(|error| error.to_string())?;
        let own = prepared.held_scene();
        // What a load by address holds comes along with the load.
        let mut loaded = AssetFiles::default();
        for content in self
            .runtime
            .iter()
            .flat_map(|runtime| runtime.loaded_content())
        {
            loaded.extend(&PartMedia::files_in(content));
        }
        let mut needs = DrawDependencies::from_components(&own)?;
        needs.meshes.retain(|id| !loaded.meshes.contains(id));
        needs.lod_meshes.retain(|id| !loaded.meshes.contains(id));
        (needs.texture_roles).retain(|id, _| !loaded.textures.contains(id));
        let mut meshes = target.content.meshes().clone();
        for id in needs.meshes.iter().chain(&needs.lod_meshes) {
            if let (false, Some(mesh)) = (meshes.contains_key(id), self.content.meshes().get(id)) {
                meshes.insert(id.clone(), mesh.clone());
            }
        }
        let mut textures = target.content.loaded_textures().clone();
        let atlases = match self.content.atlases() {
            None => target.content.atlases().cloned(),
            Some(own) => {
                let mut atlases = target.content.atlases().map(|map| (**map).clone());
                let missing =
                    (needs.sprite_textures.iter()).filter(|id| !textures.contains_key(*id));
                atlases
                    .get_or_insert_with(Default::default)
                    .extend_from(own, missing);
                atlases.filter(|map| !map.is_empty()).map(Arc::new)
            }
        };
        let mut wanted: Vec<_> = needs.texture_roles.into_keys().collect();
        self.with_language_assets(&mut wanted);
        for id in &wanted {
            if let (false, Some(texture)) = (
                textures.contains_key(id),
                self.content.loaded_textures().get(id),
            ) {
                textures.insert(id.clone(), texture.clone());
            }
        }
        let mut sounds = own.sound_asset_references().assets;
        sounds.retain(|id| !loaded.sounds.contains(id));
        let mut wanted: Vec<_> = sounds.into_iter().collect();
        self.with_language_assets(&mut wanted);
        let held = self.held_sounds();
        for id in &wanted {
            if let (false, Some(sound)) = (target.sounds.contains_key(id), held.get(id)) {
                target.sounds.insert(id.clone(), sound.clone());
            }
        }
        let mut clips =
            RuntimeScene::from_components(Box::new(own))?.active_animation_clip_ids()?;
        clips.retain(|id| !loaded.clips.contains(id));
        target.clips.adopt_missing(&self.clips, &clips);
        // A World Part's, when a kept object came with one.
        if let Some(held) = self.runtime.as_ref().and_then(|runtime| runtime.clips()) {
            let held = rot_behavior::Clips::clone(held);
            target.clips.adopt_missing(&held.into(), &clips);
        }
        target.content = Content::from_packed_frame(
            prepared.initial_frame().clone(),
            meshes,
            textures,
            atlases,
        )?;
        target.prepared = prepared;
        Ok(arrival)
    }

    /// Add what each language uses instead of the assets in `ids`.
    fn with_language_assets(&self, ids: &mut Vec<String>) {
        if let Some(assets) = &self.language_assets {
            let others: Vec<_> = ids
                .iter()
                .flat_map(|id| assets.replacements(id))
                .map(str::to_owned)
                .collect();
            ids.extend(others);
        }
    }

    /// After this destination started: when Audio Sources arrived kept and
    /// still play, take over the running scene's output so their voices go
    /// on, retiring every other voice. Otherwise the destination keeps the
    /// fresh output its Reset made and the old one closes with its scene.
    pub(super) fn carry_audio(&mut self, previous: &mut rot_app::audio::Output) {
        let Some(runtime) = self.runtime.as_ref() else {
            return;
        };
        let kept = runtime.kept_sounds();
        if kept.is_empty() {
            return;
        }
        let mut audio = std::mem::take(previous);
        audio.carry(self.sounds.clone(), None, &kept);
        audio.set_mixer(
            runtime.audio_mixer(),
            runtime.ui_session().paused || runtime.time_scale() == 0.0,
        );
        self.audio = audio;
    }

    /// Report a refused load and go on with the running scene from
    /// `host_tick`.
    pub(super) fn refuse_load(&mut self, message: String, host_tick: Option<u64>) {
        let Some(runtime) = self.runtime.as_mut() else {
            return;
        };
        runtime.refuse_scene_load(message);
        if let Some(entry) = runtime.script_logs().last() {
            super::emit_script_entries(
                std::slice::from_ref(entry),
                self.script_logs_to_stderr,
                runtime,
            );
        }
        // This host step ran no tick; the next one continues the runtime.
        if let Some(host_tick) = host_tick {
            self.host_tick_origin = host_tick.saturating_sub(runtime.tick());
        }
    }
}
