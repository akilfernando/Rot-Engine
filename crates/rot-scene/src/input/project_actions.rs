//! The project's Input Actions map, kept in `.rot-project.json` under
//! `actions`. Every scene in the project uses it; a saved scene holds none.
//!
//! The editor owns writes. This reader is for tests and tools that need the
//! map a project's scenes run with.
use std::path::Path;

use serde::{Deserialize, Deserializer};

use super::{validate_action_map, ActionMap};

/// The project settings file beside the scenes.
pub const PROJECT_SETTINGS_FILE: &str = ".rot-project.json";

/// Upper bound for the settings file this reader accepts.
const MAX_SETTINGS_BYTES: u64 = 8 * 1024 * 1024;

/// The line shown when a saved scene still holds actions.
pub fn scene_actions_refusal(file: &str) -> String {
    format!(
        "{file} holds Input Actions. Input Actions now belong to the project: move the scene's \"actions\" into {PROJECT_SETTINGS_FILE}."
    )
}

/// Deserialize a map and check it, for `#[serde(deserialize_with)]`.
pub fn deserialize_checked_actions<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<ActionMap, D::Error> {
    let actions = ActionMap::deserialize(deserializer)?;
    validate_action_map(&actions).map_err(serde::de::Error::custom)?;
    Ok(actions)
}

/// The `actions` of a project settings document. Other keys are ignored.
pub fn project_actions_from_json(bytes: &[u8]) -> Result<ActionMap, String> {
    #[derive(Deserialize)]
    struct Only {
        #[serde(default, deserialize_with = "deserialize_checked_actions")]
        actions: ActionMap,
    }
    serde_json::from_slice::<Only>(bytes)
        .map(|only| only.actions)
        .map_err(|error| format!("{PROJECT_SETTINGS_FILE}: {error}"))
}

/// Read the map of the project in `directory`. A project without a settings
/// file, or a file without `actions`, has no actions.
pub fn read_project_actions(directory: &Path) -> Result<ActionMap, String> {
    use std::io::Read;
    let path = directory.join(PROJECT_SETTINGS_FILE);
    let file = match std::fs::File::open(&path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(ActionMap::new())
        }
        Err(error) => return Err(format!("{PROJECT_SETTINGS_FILE}: {error}")),
    };
    let mut bytes = Vec::new();
    file.take(MAX_SETTINGS_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("{PROJECT_SETTINGS_FILE}: {error}"))?;
    if bytes.len() as u64 > MAX_SETTINGS_BYTES {
        return Err(format!(
            "{PROJECT_SETTINGS_FILE} exceeds the 8 MiB size limit."
        ));
    }
    project_actions_from_json(&bytes)
}

/// Put `actions` into the project's settings file, keeping its other keys,
/// for tests and tools. The editor writes through its own guarded path.
pub fn write_project_actions(directory: &Path, actions: &ActionMap) -> Result<(), String> {
    validate_action_map(actions).map_err(|error| error.to_string())?;
    let path = directory.join(PROJECT_SETTINGS_FILE);
    let mut settings = match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice::<serde_json::Map<String, serde_json::Value>>(&bytes)
            .map_err(|error| format!("{PROJECT_SETTINGS_FILE}: {error}"))?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Default::default(),
        Err(error) => return Err(format!("{PROJECT_SETTINGS_FILE}: {error}")),
    };
    if actions.is_empty() {
        settings.remove("actions");
    } else {
        settings.insert(
            "actions".into(),
            serde_json::to_value(actions).map_err(|error| error.to_string())?,
        );
    }
    let bytes = serde_json::to_vec_pretty(&settings).map_err(|error| error.to_string())?;
    std::fs::write(path, bytes).map_err(|error| format!("{PROJECT_SETTINGS_FILE}: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_project_map_and_ignores_other_settings() {
        let dir = tempfile::tempdir().unwrap();
        assert!(read_project_actions(dir.path()).unwrap().is_empty());
        std::fs::write(
            dir.path().join(PROJECT_SETTINGS_FILE),
            br#"{"player":{"title":"Kept"}}"#,
        )
        .unwrap();
        assert!(read_project_actions(dir.path()).unwrap().is_empty());
        std::fs::write(
            dir.path().join(PROJECT_SETTINGS_FILE),
            br#"{"player":{"title":"Kept"},"actions":{"jump":{"kind":{"type":"button","keys":["space"]}}}}"#,
        )
        .unwrap();
        let actions = read_project_actions(dir.path()).unwrap();
        assert_eq!(actions.keys().collect::<Vec<_>>(), ["jump"]);
        std::fs::write(
            dir.path().join(PROJECT_SETTINGS_FILE),
            br#"{"actions":{"bad id":{"kind":{"type":"button","keys":[]}}}}"#,
        )
        .unwrap();
        assert!(read_project_actions(dir.path()).is_err());
    }
}
