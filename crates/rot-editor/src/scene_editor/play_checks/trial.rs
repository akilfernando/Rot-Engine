//! Try a saved Play Check on the current saved scene, once.
//!
//! The run uses a copy of the check with the scene's digest replaced. It is
//! offered only when the scene is all that changed, never writes the saved
//! check, and its receipt says what it was.

use super::*;
use std::path::Path;

#[cfg(all(test, any(target_os = "linux", windows)))]
pub(super) mod tests;

const TRIAL: &str = "current_scene";
const OFFERED: &str = "can_run_current_scene";

fn name_scene(receipt: &mut Value, scene: &Path) {
    receipt["scene_file"] = json!(scene.file_name().unwrap_or_default().to_string_lossy());
}

/// Mark a receipt as a run on the current scene, and name that scene.
pub(super) fn label(receipt: &mut Value, scene: &Path) {
    receipt[TRIAL] = json!(true);
    name_scene(receipt, scene);
}

/// Mark an out-of-date result whose check can be tried on `scene`.
pub(super) fn offer(receipt: &mut Value, scene: &Path) {
    receipt[OFFERED] = json!(true);
    name_scene(receipt, scene);
}

pub(super) fn is_trial(receipt: &Value) -> bool {
    receipt[TRIAL] == true
}

/// Whether Results offers a run on the current scene beside this one: after
/// an edit to the scene alone, and again after such a run, for the next edit.
pub(super) fn offered(receipt: &Value) -> bool {
    receipt[OFFERED] == true || is_trial(receipt) && receipt["report"]["status"] != "stale"
}

pub(super) fn check_single_scene(case: &PlayCheck) -> Result<(), String> {
    match case.scene_load {
        Some(_) => Err(Text::PlayChecksOneSceneOnly.plain().into()),
        None => Ok(()),
    }
}

/// Whether the scene's own digest is the one thing that no longer matches.
pub(super) fn only_scene_changed(case: &PlayCheck, current: &CheckIdentity) -> bool {
    let with_scene = CheckIdentity {
        scene_sha256: current.scene_sha256.clone(),
        ..case.identity.clone()
    };
    case.scene_load.is_none()
        && case.identity.scene_sha256 != current.scene_sha256
        && with_scene.stale_fields(current).is_empty()
}
