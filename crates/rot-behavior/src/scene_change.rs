//! Following a scene load without a window: the destination starts from the
//! running scene's committed data and kept objects. Play Checks and play
//! tests both change scenes here, in the order the editor's Play does.
use std::collections::BTreeMap;
use std::sync::Arc;

use rot_scene::component_scene::ComponentScene;

use crate::kept::KeptArrival;
use crate::play_test::PlayTestAssets;
use crate::{Diagnostic, Engine, Runtime};

/// A scene about to start, with the kept objects in it.
pub(crate) struct NextScene {
    scene: ComponentScene,
    pub(crate) kept: Option<KeptArrival>,
}

impl NextScene {
    /// `scene` without anything from the running one.
    pub(crate) fn alone(scene: &ComponentScene) -> Self {
        Self {
            scene: scene.clone(),
            kept: None,
        }
    }

    /// Add what `source` keeps to `scene`. An error is a refusal: the running
    /// scene is as it was, so a game goes on there.
    pub(crate) fn with_kept(source: &Runtime, scene: &ComponentScene) -> Result<Self, String> {
        let mut next = Self::alone(scene);
        next.kept = source.carry_kept_into(&mut next.scene)?;
        Ok(next)
    }

    /// The script source IDs the kept objects brought, with the ID each has
    /// in the scene it left. `scene` is the destination without them.
    pub(crate) fn brought(&self, scene: &ComponentScene) -> BTreeMap<String, String> {
        let Some(kept) = &self.kept else {
            return BTreeMap::new();
        };
        let next = &self.scene;
        let new = |id: &&String| {
            !scene.sources.contains_key(*id)
                && !scene.script_files.contains_key(*id)
                && !scene.script_modules.contains_key(*id)
        };
        (next.sources.keys())
            .chain(next.script_files.keys())
            .chain(next.script_modules.keys())
            .filter(new)
            .map(|id| (id.clone(), kept.renamed.get(id).unwrap_or(id).clone()))
            .collect()
    }
}

/// Start `next`, listed as `file`, with what `source` hands over. The caller
/// took the request and still owns the scene it leaves. Animation clips come
/// from `assets` alone: saved Play Checks depend on that.
pub(crate) fn start_next_scene(
    source_engine: &Engine,
    source: &Runtime,
    file: String,
    next: NextScene,
    assets: PlayTestAssets,
) -> Result<(Engine, Runtime), Diagnostic> {
    let NextScene { scene, kept } = next;
    let PlayTestAssets {
        clips,
        mut meshes,
        mut sound_durations,
        mut sound_beats,
    } = assets;
    if kept.is_some() {
        // Kept sources' sounds come with them, as the player adopts the
        // running scene's sounds the destination lacks.
        for (id, seconds) in &source_engine.sound_durations {
            sound_durations.entry(id.clone()).or_insert(*seconds);
        }
        for (id, beat) in source_engine.sound_beats.iter() {
            sound_beats.entry(id.clone()).or_insert(*beat);
        }
        let missing: Vec<_> = source_engine
            .collision_meshes
            .iter()
            .filter(|(id, _)| !meshes.contains_key(*id))
            .collect();
        if !missing.is_empty() {
            let all = Arc::make_mut(&mut meshes);
            for (id, mesh) in missing {
                all.insert(id.clone(), mesh.clone());
            }
        }
    }
    let session = source.scene_session_for(file).with_kept(kept);
    let mut engine = Engine::with_cancellation(
        source_engine.limits.clone(),
        Arc::clone(&source_engine.cancel),
    )?;
    engine.set_commands_enabled(source_engine.commands_enabled);
    engine.set_clips(clips);
    engine.set_collision_meshes(meshes);
    engine.set_sound_durations(sound_durations);
    engine.set_sound_beats(sound_beats);
    engine.set_addressed(source_engine.addressed.clone());
    let next = engine.reset_component_with_session(&scene, 0, false, session)?;
    Ok((engine, next))
}
