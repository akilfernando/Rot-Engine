//! Following a scene load without a window: the destination starts from the
//! running scene's committed data and kept objects. Play Checks and play
//! tests both change scenes here, in the order the editor's Play does.
use std::sync::Arc;

use rot_scene::component_scene::ComponentScene;

use crate::play_test::PlayTestAssets;
use crate::{Diagnostic, Engine, Runtime};

pub(crate) enum SceneChangeError {
    /// The kept objects cannot join the destination. The running scene is as
    /// it was, so a game goes on there.
    Refused(String),
    /// The destination did not start.
    Start(Diagnostic),
}

/// Start `scene`, listed as `file`, with what `source` hands over. The caller
/// took the request and still owns the scene it leaves.
pub(crate) fn start_next_scene(
    source_engine: &Engine,
    source: &Runtime,
    file: String,
    scene: &ComponentScene,
    assets: PlayTestAssets,
) -> Result<(Engine, Runtime), SceneChangeError> {
    let mut scene = scene.clone();
    let kept = source
        .carry_kept_into(&mut scene)
        .map_err(SceneChangeError::Refused)?;
    let PlayTestAssets {
        mut clips,
        mut meshes,
        mut sound_durations,
        mut sound_beats,
    } = assets;
    if kept.is_some() {
        // What kept objects use comes with them, as the player adopts the
        // running scene's assets the destination lacks.
        for (id, clip) in &source_engine.clips {
            clips.entry(id.clone()).or_insert_with(|| Arc::clone(clip));
        }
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
    )
    .map_err(SceneChangeError::Start)?;
    engine.set_commands_enabled(source_engine.commands_enabled);
    engine.set_clips(clips);
    engine.set_collision_meshes(meshes);
    engine.set_sound_durations(sound_durations);
    engine.set_sound_beats(sound_beats);
    let next = engine
        .reset_component_with_session(&scene, 0, false, session)
        .map_err(SceneChangeError::Start)?;
    Ok((engine, next))
}
