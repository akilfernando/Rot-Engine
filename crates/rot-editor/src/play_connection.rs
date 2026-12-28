//! The Connection choice beside Players, like Unity's Network Simulator
//! presets: Play's network made slow and uneven for testing, kept for each
//! project in the editor's own settings, never in the scene. It applies
//! to the editor's game and to every extra player Play starts.
use rot_app::NetConditions;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// A preset's or Custom's three numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Numbers {
    pub delay_ms: u32,
    pub jitter_ms: u32,
    pub stall_percent: f32,
}

impl Numbers {
    const fn new(delay_ms: u32, jitter_ms: u32, stall_percent: f32) -> Self {
        Self {
            delay_ms,
            jitter_ms,
            stall_percent,
        }
    }

    /// Within the limits the game's network takes.
    pub fn clamped(self) -> Self {
        Self {
            delay_ms: self.delay_ms.min(rot_app::MAX_DELAY_MS),
            jitter_ms: self.jitter_ms.min(rot_app::MAX_JITTER_MS),
            stall_percent: if self.stall_percent.is_finite() {
                self.stall_percent.clamp(0.0, rot_app::MAX_STALL_PERCENT)
            } else {
                0.0
            },
        }
    }
}

/// The Connection beside Players.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Connection {
    #[default]
    Good,
    Fair,
    Slow,
    Poor,
    Custom(Numbers),
}

impl Connection {
    /// The named choices, in the order the menu lists them.
    pub const PRESETS: [Self; 4] = [Self::Good, Self::Fair, Self::Slow, Self::Poor];

    /// What each choice does. The presets are this editor's own choice:
    /// a home line, a busy line and a poor mobile line.
    pub fn numbers(self) -> Numbers {
        match self {
            Self::Good => Numbers::new(0, 0, 0.0),
            Self::Fair => Numbers::new(40, 10, 0.0),
            Self::Slow => Numbers::new(120, 40, 0.5),
            Self::Poor => Numbers::new(250, 150, 3.0),
            Self::Custom(numbers) => numbers.clamped(),
        }
    }

    /// The conditions Play's network gets; none for a connection that
    /// changes nothing.
    pub fn conditions(self) -> Option<NetConditions> {
        let Numbers {
            delay_ms,
            jitter_ms,
            stall_percent,
        } = self.numbers();
        NetConditions::new(delay_ms, jitter_ms, stall_percent)
            .ok()
            .filter(|conditions| !conditions.is_off())
    }

    fn name(self) -> &'static str {
        match self {
            Self::Good => "good",
            Self::Fair => "fair",
            Self::Slow => "slow",
            Self::Poor => "poor",
            Self::Custom(_) => "custom",
        }
    }

    fn json(self, project: &Path) -> Value {
        let mut value = json!({"project": project, "connection": self.name()});
        if let Self::Custom(numbers) = self {
            value["delay_ms"] = json!(numbers.delay_ms);
            value["jitter_ms"] = json!(numbers.jitter_ms);
            value["stall_percent"] = json!(numbers.stall_percent);
        }
        value
    }
}

/// The most projects whose Connection the settings remember.
const MAX_PROJECTS: usize = 10;

/// `play_connections` in the editor's settings: `[{"project": PATH,
/// "connection": "fair" | "slow" | "poor" | "custom", and for custom
/// "delay_ms", "jitter_ms", "stall_percent"}]`, each folder once. Good is
/// not stored.
pub fn parse(value: &Value) -> Result<Vec<(PathBuf, Connection)>, String> {
    let invalid = || "Invalid play_connections preference.".to_string();
    let entries = value
        .as_array()
        .filter(|entries| entries.len() <= MAX_PROJECTS)
        .ok_or_else(invalid)?;
    let mut result: Vec<(PathBuf, Connection)> = Vec::with_capacity(entries.len());
    for entry in entries {
        let object = entry.as_object().ok_or_else(invalid)?;
        let project = entry["project"]
            .as_str()
            .filter(|path| path.len() <= 4096)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .ok_or_else(invalid)?;
        let (connection, fields) = match entry["connection"].as_str() {
            Some("fair") => (Connection::Fair, 2),
            Some("slow") => (Connection::Slow, 2),
            Some("poor") => (Connection::Poor, 2),
            Some("custom") => {
                let millis = |key: &str| {
                    entry[key]
                        .as_u64()
                        .and_then(|value| u32::try_from(value).ok())
                        .ok_or_else(invalid)
                };
                let numbers = Numbers::new(
                    millis("delay_ms")?,
                    millis("jitter_ms")?,
                    entry["stall_percent"].as_f64().ok_or_else(invalid)? as f32,
                );
                if numbers.clamped() != numbers {
                    return Err(invalid());
                }
                (Connection::Custom(numbers), 5)
            }
            _ => return Err(invalid()),
        };
        if object.len() != fields || result.iter().any(|(old, _)| old == &project) {
            return Err(invalid());
        }
        result.push((project, connection));
    }
    Ok(result)
}

/// The settings' `play_connections`, or nothing when every project is Good.
pub fn json(connections: &[(PathBuf, Connection)]) -> Option<Value> {
    (!connections.is_empty()).then(|| {
        json!(connections
            .iter()
            .map(|(project, connection)| connection.json(project))
            .collect::<Vec<_>>())
    })
}

impl crate::workspace::Workspace {
    /// The Connection for the project in `root`: Good unless set.
    pub fn play_connection(&self, root: &Path) -> Connection {
        self.prefs
            .play_connections
            .iter()
            .find(|(project, _)| project == root)
            .map_or(Connection::Good, |(_, connection)| *connection)
    }

    /// Remember the Connection for the project in `root`, in the editor's
    /// own settings: Good forgets the project.
    pub fn set_play_connection(&mut self, root: &Path, connection: Connection) {
        if self.play_connection(root) == connection {
            return;
        }
        let connections = &mut self.prefs.play_connections;
        connections.retain(|(project, _)| project != root);
        if connection != Connection::Good {
            connections.insert(0, (root.to_path_buf(), connection));
            connections.truncate(MAX_PROJECTS);
        }
        self.changed();
        self.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::Workspace;

    #[test]
    fn the_connection_is_kept_per_project_across_a_restart_and_checked() {
        let folder = tempfile::tempdir().unwrap();
        let settings = folder.path().join("editor.json");
        let (a, b) = (folder.path().join("a"), folder.path().join("b"));
        let mut workspace = Workspace::at_for_test(settings.clone());
        assert_eq!(workspace.play_connection(&a), Connection::Good);
        let custom = Connection::Custom(Numbers::new(75, 30, 2.5));
        workspace.set_play_connection(&a, Connection::Slow);
        workspace.set_play_connection(&b, custom);
        // A restart reads them back from the editor's own settings.
        let restarted = Workspace::at_for_test(settings.clone());
        assert_eq!(restarted.play_connection(&a), Connection::Slow);
        assert_eq!(restarted.play_connection(&b), custom);
        let saved: Value = serde_json::from_slice(&std::fs::read(&settings).unwrap()).unwrap();
        assert_eq!(saved["play_connections"][0]["connection"], "custom");
        assert_eq!(saved["play_connections"][0]["delay_ms"], 75);
        // Good forgets the project.
        workspace.set_play_connection(&a, Connection::Good);
        assert_eq!(workspace.prefs.play_connections, vec![(b.clone(), custom)]);

        // Presets and Custom give the game's conditions; Good gives none.
        assert_eq!(Connection::Good.conditions(), None);
        let slow = Connection::Slow.conditions().unwrap();
        assert_eq!(
            (slow.delay_ms, slow.jitter_ms, slow.stall_percent),
            (120, 40, 0.5)
        );
        let custom = custom.conditions().unwrap();
        assert_eq!(
            (custom.delay_ms, custom.jitter_ms, custom.stall_percent),
            (75, 30, 2.5)
        );
        for preset in Connection::PRESETS {
            assert!(NetConditions::new(
                preset.numbers().delay_ms,
                preset.numbers().jitter_ms,
                preset.numbers().stall_percent
            )
            .is_ok());
        }
        assert_eq!(
            Connection::Custom(Numbers::new(9_000, 9_000, 50.0)).numbers(),
            Numbers::new(
                rot_app::MAX_DELAY_MS,
                rot_app::MAX_JITTER_MS,
                rot_app::MAX_STALL_PERCENT
            )
        );

        for bad in [
            json!([{"project": b, "connection": "good"}]),
            json!([{"project": b, "connection": "fast"}]),
            json!([{"project": "relative", "connection": "slow"}]),
            json!([{"project": b, "connection": "slow", "delay_ms": 1}]),
            json!([{"project": b, "connection": "custom", "delay_ms": 1, "jitter_ms": 1}]),
            json!([{"project": b, "connection": "custom", "delay_ms": 501, "jitter_ms": 0, "stall_percent": 0}]),
            json!([{"project": b, "connection": "slow"}, {"project": b, "connection": "poor"}]),
            json!(vec![json!({"project": b, "connection": "slow"}); 11]),
        ] {
            assert!(parse(&bad).is_err(), "{bad}");
        }
    }
}
