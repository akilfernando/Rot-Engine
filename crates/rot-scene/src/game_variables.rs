//! Project-wide Game Variables: a name, a type and a default. Every Visual
//! Script and Lua script reads and sets them during Play; they keep their
//! values across scene loads and return to their defaults when Play starts.
//! The list lives in `.rot-project.json` under `variables` and reaches a
//! built game through its creation manifest.
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeSet;

/// Most Game Variables in a project.
pub const MAX_GAME_VARIABLES: usize = 64;
/// Longest text default, in bytes.
pub const MAX_TEXT_BYTES: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameVariableType {
    Number,
    Boolean,
    Text,
}

impl GameVariableType {
    pub const ALL: [Self; 3] = [Self::Number, Self::Boolean, Self::Text];

    /// The name used in files and over MCP.
    pub fn name(self) -> &'static str {
        match self {
            Self::Number => "number",
            Self::Boolean => "boolean",
            Self::Text => "text",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|ty| ty.name() == name)
    }

    /// In words, with an article: "a number".
    pub fn described(self) -> &'static str {
        match self {
            Self::Number => "a number",
            Self::Boolean => "a Boolean",
            Self::Text => "text",
        }
    }

    /// What a new variable of this type starts as.
    pub fn zero(self) -> GameValue {
        match self {
            Self::Number => GameValue::Number(0.0),
            Self::Boolean => GameValue::Boolean(false),
            Self::Text => GameValue::Text(String::new()),
        }
    }
}

/// A Game Variable's value.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum GameValue {
    Boolean(bool),
    Number(f64),
    Text(String),
}

impl GameValue {
    pub fn ty(&self) -> GameVariableType {
        match self {
            Self::Number(_) => GameVariableType::Number,
            Self::Boolean(_) => GameVariableType::Boolean,
            Self::Text(_) => GameVariableType::Text,
        }
    }
}

/// Whole numbers are written without a fraction, as `3` rather than `3.0`.
impl Serialize for GameValue {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Boolean(flag) => serializer.serialize_bool(*flag),
            Self::Number(number) if number.fract() == 0.0 && number.abs() < 1e15 => {
                serializer.serialize_i64(*number as i64)
            }
            Self::Number(number) => serializer.serialize_f64(*number),
            Self::Text(text) => serializer.serialize_str(text),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GameVariable {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: GameVariableType,
    pub default: GameValue,
}

/// Check a whole list: names follow the Visual Script variable rule and are
/// unique, each default has the variable's type, and there are at most
/// [`MAX_GAME_VARIABLES`].
pub fn validate(list: &[GameVariable]) -> Result<(), String> {
    if list.len() > MAX_GAME_VARIABLES {
        return Err(format!(
            "A project has at most {MAX_GAME_VARIABLES} Game Variables."
        ));
    }
    let mut names = BTreeSet::new();
    for variable in list {
        if !rot_assets::visual_script::is_variable_name(&variable.name) {
            return Err(format!(
                "Game Variable name {:?} is not valid; use up to 64 letters, digits and _, not starting with a digit.",
                variable.name
            ));
        }
        if !names.insert(variable.name.as_str()) {
            return Err(format!(
                "Game Variable {:?} is listed twice.",
                variable.name
            ));
        }
        match &variable.default {
            GameValue::Number(number) if !number.is_finite() => {
                return Err(format!(
                    "Game Variable {:?} needs a finite default.",
                    variable.name
                ))
            }
            GameValue::Text(text) if text.len() > MAX_TEXT_BYTES => {
                return Err(format!(
                    "Game Variable {:?} has a default over {MAX_TEXT_BYTES} bytes.",
                    variable.name
                ))
            }
            _ => {}
        }
        if variable.default.ty() != variable.ty {
            return Err(format!(
                "Game Variable {:?} is {} but its default is {}.",
                variable.name,
                variable.ty.described(),
                variable.default.ty().described()
            ));
        }
    }
    Ok(())
}

/// Deserialize a list and check it, for `#[serde(deserialize_with)]`.
pub fn deserialize_checked<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<GameVariable>, D::Error> {
    let list = Vec::<GameVariable>::deserialize(deserializer)?;
    validate(&list).map_err(serde::de::Error::custom)?;
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn variable(name: &str, ty: GameVariableType, default: GameValue) -> GameVariable {
        GameVariable {
            name: name.into(),
            ty,
            default,
        }
    }

    #[test]
    fn a_list_round_trips_with_whole_numbers_written_plainly() {
        let list = vec![
            variable("presses", GameVariableType::Number, GameValue::Number(0.0)),
            variable("speed", GameVariableType::Number, GameValue::Number(1.5)),
            variable(
                "door_open",
                GameVariableType::Boolean,
                GameValue::Boolean(true),
            ),
            variable(
                "player",
                GameVariableType::Text,
                GameValue::Text("Ana".into()),
            ),
        ];
        let json = serde_json::to_string(&list).unwrap();
        assert_eq!(
            json,
            r#"[{"name":"presses","type":"number","default":0},{"name":"speed","type":"number","default":1.5},{"name":"door_open","type":"boolean","default":true},{"name":"player","type":"text","default":"Ana"}]"#
        );
        let read: Vec<GameVariable> = serde_json::from_str(&json).unwrap();
        assert_eq!(read, list);
        validate(&read).unwrap();
    }

    #[test]
    fn bad_lists_are_refused_with_the_variable_named() {
        let number = |name: &str| variable(name, GameVariableType::Number, GameValue::Number(0.0));
        let twice = validate(&[number("score"), number("score")]).unwrap_err();
        assert!(twice.contains("\"score\" is listed twice"), "{twice}");
        let bad_name = validate(&[number("2fast")]).unwrap_err();
        assert!(bad_name.contains("\"2fast\""), "{bad_name}");
        let keyword = validate(&[number("end")]).unwrap_err();
        assert!(keyword.contains("\"end\""), "{keyword}");
        let wrong = validate(&[variable(
            "lives",
            GameVariableType::Number,
            GameValue::Text("3".into()),
        )])
        .unwrap_err();
        assert!(
            wrong.contains("\"lives\" is a number but its default is text"),
            "{wrong}"
        );
        let many: Vec<_> = (0..=MAX_GAME_VARIABLES)
            .map(|index| number(&format!("v{index}")))
            .collect();
        assert!(validate(&many).unwrap_err().contains("at most 64"));
        assert!(validate(&many[..MAX_GAME_VARIABLES]).is_ok());
        assert!(serde_json::from_str::<GameVariable>(
            r#"{"name":"a","type":"number","default":0,"extra":1}"#
        )
        .is_err());
    }
}
