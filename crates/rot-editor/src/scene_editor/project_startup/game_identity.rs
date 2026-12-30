//! The durable storage and discovery key belongs to a game, not its current path.
//! This setting lives outside the replaceable Player profile.
use super::{error, Observation, Settings};
use serde::{Deserialize, Deserializer, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(in crate::scene_editor) enum GameIdentity {
    Id(String),
    LegacyName(String),
}

impl GameIdentity {
    pub(in crate::scene_editor) fn fresh() -> Result<Self, String> {
        let mut bytes = [0_u8; 16];
        rot_support::platform::ipc::unpredictable_bytes(&mut bytes)
            .map_err(|cause| format!("Couldn't create a Game ID. {cause}"))?;
        Ok(Self::Id(format!("{:032x}", u128::from_be_bytes(bytes))))
    }

    fn validate(&self) -> Result<(), &'static str> {
        match self {
            Self::Id(id)
                if id.len() == 32 && id.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')) =>
            {
                Ok(())
            }
            Self::Id(_) => Err("A Game ID needs 32 lowercase hexadecimal digits."),
            // Preserve the exact basename, including spaces and characters which
            // the old player maps to a portable name. A slash was never a basename.
            Self::LegacyName(name)
                if !matches!(name.as_str(), "" | "." | "..")
                    && name.len() <= 1024
                    && !name.contains(['/', '\0']) =>
            {
                Ok(())
            }
            Self::LegacyName(_) => Err("Enter the original project folder name without a path."),
        }
    }

    /// The player applies game_directory_name exactly once at startup.
    pub(in crate::scene_editor) fn raw_key(&self) -> String {
        match self {
            Self::Id(id) => format!("rot/{id}"),
            Self::LegacyName(name) => name.clone(),
        }
    }
}

pub(super) fn present<'de, D: Deserializer<'de>>(d: D) -> Result<Option<GameIdentity>, D::Error> {
    let value = GameIdentity::deserialize(d)?;
    value.validate().map_err(serde::de::Error::custom)?;
    Ok(Some(value))
}

pub(in crate::scene_editor) fn new_project_settings(name: &str) -> Result<Vec<u8>, String> {
    // A valid folder name can exceed the player title's 128 UTF-8 bytes.
    let title = name[..name.floor_char_boundary(128)].trim_end();
    let settings = Settings {
        game_identity: Some(GameIdentity::fresh()?),
        player: super::PlayerWindow {
            title: Some(title.to_owned()),
            ..Default::default()
        },
        ..Settings::default()
    };
    serde_json::to_vec_pretty(&settings).map_err(error)
}

impl Observation {
    pub(in crate::scene_editor) fn game_identity(&self) -> Option<&GameIdentity> {
        self.game_identity.as_ref()
    }

    pub(in crate::scene_editor) fn build_game_key(&self) -> Result<String, String> {
        self.game_identity()
            .map(GameIdentity::raw_key)
            .ok_or_else(|| crate::strings::Text::GameIdRequired.plain().to_owned())
    }

    pub(crate) fn discovery_name(&self) -> Option<String> {
        self.game_identity()
            .map(|key| rot_support::save_data::game_directory_name(&key.raw_key()))
    }

    pub(in crate::scene_editor) fn set_game_identity(
        &self,
        identity: GameIdentity,
    ) -> Result<(), String> {
        identity.validate().map_err(str::to_owned)?;
        self.with_lock(|| {
            let mut settings = self.settings_value()?;
            if settings.game_identity.is_some() && matches!(&identity, GameIdentity::LegacyName(_))
            {
                return Err("This project already has a Game ID.".to_owned());
            }
            settings.game_identity = Some(identity);
            self.publish_settings(&settings)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene_editor::project_startup::SETTINGS;
    use rot_app::creation::PlayerWindow;
    use rot_support::save_data::game_directory_name;
    use std::fs;

    const EXAMPLE: &str = "1234567890abcdef1234567890abcdef";

    #[test]
    fn long_project_names_seed_a_valid_title_at_a_character_boundary() {
        let name = format!("{} 夜", "a".repeat(126));
        let settings: Settings =
            serde_json::from_slice(&new_project_settings(&name).unwrap()).unwrap();
        settings.player.validate_project().unwrap();
        assert_eq!(settings.player.title, Some("a".repeat(126)));
    }

    #[test]
    fn bundled_games_have_distinct_fixed_ids() {
        use std::{collections::BTreeSet, path::Path};

        let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
        let content = examples.join("content");
        let mut games = vec![
            examples.join("rot-yard"),
            examples.join("rot-platformer"),
            content.clone(),
        ];
        for child in fs::read_dir(content).unwrap() {
            let child = child.unwrap();
            if child.file_type().unwrap().is_dir()
                && fs::read_dir(child.path()).unwrap().any(|entry| {
                    let file = entry.unwrap().file_name();
                    let name = file.to_string_lossy();
                    name == "scene.json" || name.ends_with(".scene.json")
                })
            {
                games.push(child.path());
            }
        }
        let mut ids = BTreeSet::new();
        for root in games {
            let path = root.join(SETTINGS);
            let bytes = fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            let settings: Settings = serde_json::from_slice(&bytes)
                .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            let Some(GameIdentity::Id(id)) = settings.game_identity else {
                panic!("Missing Game ID for {}", path.display())
            };
            assert!(ids.insert(id), "Repeated Game ID at {}", path.display());
        }
    }

    #[test]
    fn a_game_identity_has_one_explicit_valid_namespace() {
        let current = GameIdentity::Id(EXAMPLE.to_owned());
        assert_eq!(current.raw_key(), format!("rot/{EXAMPLE}"));
        let read = |content: &str| {
            serde_json::from_str::<Settings>(&format!(r#"{{"game_identity":{content}}}"#))
        };
        let value = serde_json::to_string(&current).unwrap();
        assert_eq!(read(&value).unwrap().game_identity.as_ref(), Some(&current));
        for bad in [
            "null",
            "{}",
            "[]",
            r#"{"id":null}"#,
            r#"{"id":""}"#,
            r#"{"id":"1234567890abcdef1234567890abcde"}"#,
            r#"{"id":"1234567890ABCDEF1234567890abcdef"}"#,
            r#"{"id":"1234567890abcdef1234567890abcdeg"}"#,
            r#"{"id":"1234567890abcdef1234567890abcdef","legacy_name":"Demo"}"#,
            r#"{"legacy_name":"rot/1234567890abcdef1234567890abcdef"}"#,
            r#"{"legacy_name":"."}"#,
            r#"{"legacy_name":".."}"#,
            r#"{"legacy_name":""}"#,
            r#"{"legacy_name":"demo\u0000x"}"#,
            r#"{"legacy_name":"a","legacy_name":"b"}"#,
            r#"{"game":"other"}"#,
        ] {
            assert!(read(bad).is_err(), "{bad}");
        }
        let duplicated = format!(r#"{{"game_identity":{value},"game_identity":{value}}}"#);
        assert!(serde_json::from_str::<Settings>(&duplicated).is_err());
    }

    #[test]
    fn game_identity_survives_a_player_edit_reset_and_move_and_requires_a_current_observation() {
        let outer = tempfile::tempdir().unwrap();
        let root = outer.path().join("Demo");
        fs::create_dir(&root).unwrap();
        let read = || Observation::read(&root).unwrap();
        let unassigned = read();
        assert!(unassigned.build_game_key().is_err());
        assert!(unassigned.discovery_name().is_none());
        let first = GameIdentity::fresh().unwrap();
        let second = GameIdentity::fresh().unwrap();
        let signature = first.raw_key();
        unassigned.set_game_identity(first.clone()).unwrap();
        let prior = read();
        assert!(unassigned.set_game_identity(second.clone()).is_err());
        assert!(prior
            .set_game_identity(GameIdentity::LegacyName("Other".into()))
            .is_err());
        prior
            .set_player_window(PlayerWindow {
                title: Some("New Title".into()),
                ..PlayerWindow::default()
            })
            .unwrap();
        assert!(prior.set_game_identity(second.clone()).is_err());
        assert_eq!(read().build_game_key().unwrap(), signature);
        read().set_player_window(PlayerWindow::default()).unwrap();
        read().reset().unwrap();
        assert_eq!(read().game_identity(), Some(&first));
        let target = outer.path().join("Renamed game");
        drop(prior);
        drop(unassigned);
        fs::rename(&root, &target).unwrap();
        let moved = Observation::read(&target).unwrap();
        assert_eq!(moved.build_game_key().unwrap(), signature);
        assert_eq!(
            moved.discovery_name().unwrap(),
            game_directory_name(&signature)
        );
        moved.set_game_identity(second.clone()).unwrap();
        let fork = Observation::read(&target).unwrap();
        assert_ne!(fork.discovery_name(), moved.discovery_name());
        assert_eq!(fork.game_identity(), Some(&second));
    }

    #[test]
    fn game_identity_keeps_the_exact_previous_project_basename_for_updates() {
        for old in [
            "Demo",
            "Game 夜",
            "trailing space ",
            "back\\slash",
            ".rot-game-A",
            "NUL",
        ] {
            let renamed = tempfile::tempdir().unwrap();
            let read = || Observation::read(renamed.path()).unwrap();
            read()
                .set_game_identity(GameIdentity::LegacyName(old.to_owned()))
                .unwrap();
            let obs = read();
            assert_eq!(obs.build_game_key().unwrap(), old);
            assert_eq!(obs.discovery_name().unwrap(), game_directory_name(old));
        }
    }

    #[test]
    fn a_failed_settings_repair_cannot_erase_a_game_identity() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(SETTINGS);
        for damaged in [
            r#"{"game_identity":{"legacy_name":"Demo"},"startup_scene":null}"#,
            r#"{"game_identity":{"legacy_name":"Demo"},"unknown":true}"#,
            r#"{"game_identity":{"id":"broken"}}"#,
            r#"{"game_identity":{"legacy_name":"Demo"}"#,
        ] {
            fs::write(&path, damaged).unwrap();
            let obs = Observation::read(root.path()).unwrap();
            assert!(obs.reset().is_err());
            assert!(obs
                .set_game_identity(GameIdentity::fresh().unwrap())
                .is_err());
            assert_eq!(fs::read(&path).unwrap(), damaged.as_bytes());
        }
    }
}
