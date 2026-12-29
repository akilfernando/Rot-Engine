//! Project-wide Shader Values: up to eight named values that every material
//! shader reads as `shared.name`. A script changes one with
//! `host.shader.set`; it holds until it is set again and returns to its
//! default when Play starts. The list lives in `.rot-project.json` under
//! `shader_values` and reaches a built game through its creation manifest.
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{collections::BTreeSet, sync::Arc};

/// Most Shader Values in a project: one uniform row each.
pub const MAX_SHADER_VALUES: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShaderValueKind {
    Number,
    Vector2,
    Vector3,
    Vector4,
    /// Linear red, green and blue.
    Color,
}

impl ShaderValueKind {
    pub const ALL: [Self; 5] = [
        Self::Number,
        Self::Vector2,
        Self::Vector3,
        Self::Vector4,
        Self::Color,
    ];

    /// The name used in files and over MCP.
    pub fn name(self) -> &'static str {
        match self {
            Self::Number => "number",
            Self::Vector2 => "vector2",
            Self::Vector3 => "vector3",
            Self::Vector4 => "vector4",
            Self::Color => "color",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }

    /// In words, with an article: "a number".
    pub fn described(self) -> &'static str {
        match self {
            Self::Number => "a number",
            Self::Vector2 => "2 numbers",
            Self::Vector3 => "3 numbers",
            Self::Vector4 => "4 numbers",
            Self::Color => "a color of 3 numbers",
        }
    }

    /// How WGSL spells the type a shader reads.
    pub fn wgsl(self) -> &'static str {
        match self {
            Self::Number => "f32",
            Self::Vector2 => "vec2<f32>",
            Self::Vector3 | Self::Color => "vec3<f32>",
            Self::Vector4 => "vec4<f32>",
        }
    }

    /// How many of a row's four numbers it uses.
    pub fn lanes(self) -> usize {
        match self {
            Self::Number => 1,
            Self::Vector2 => 2,
            Self::Vector3 | Self::Color => 3,
            Self::Vector4 => 4,
        }
    }
}

/// One declared value. Numbers past the kind's own are zero.
#[derive(Clone, Debug, PartialEq)]
pub struct ShaderValue {
    pub name: String,
    pub kind: ShaderValueKind,
    pub default: [f32; 4],
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Stored {
    Number(f32),
    Vector(Vec<f32>),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    name: String,
    #[serde(rename = "type")]
    kind: ShaderValueKind,
    default: Stored,
}

impl Serialize for ShaderValue {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Row {
            name: self.name.clone(),
            kind: self.kind,
            default: match self.kind {
                ShaderValueKind::Number => Stored::Number(self.default[0]),
                kind => Stored::Vector(self.default[..kind.lanes()].to_vec()),
            },
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ShaderValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let row = Row::deserialize(deserializer)?;
        let numbers = match &row.default {
            Stored::Number(number) => std::slice::from_ref(number),
            Stored::Vector(numbers) => numbers,
        };
        let default = pack(&row.name, row.kind, numbers).map_err(serde::de::Error::custom)?;
        Ok(Self {
            name: row.name,
            kind: row.kind,
            default,
        })
    }
}

/// The numbers of a value of this kind as its uniform row, or why they do
/// not fit it.
pub fn pack(name: &str, kind: ShaderValueKind, numbers: &[f32]) -> Result<[f32; 4], String> {
    if numbers.len() != kind.lanes() {
        return Err(format!(
            "Shader Value {name:?} is {}, not {}.",
            kind.described(),
            numbers.len()
        ));
    }
    if !numbers.iter().all(|number| number.is_finite()) {
        return Err(format!("Shader Value {name:?} needs finite numbers."));
    }
    let mut row = [0.0; 4];
    row[..numbers.len()].copy_from_slice(numbers);
    Ok(row)
}

/// Whether a Shader Value or a shader's switch may have this name: letters,
/// digits and `_`, not starting with a digit or `__`, at most 64, and no
/// WGSL word or name the engine's shader functions use.
pub fn is_shader_name(name: &str) -> bool {
    crate::material_graph::valid_parameter(name)
}

/// Check a whole list: valid names, each once, finite defaults and at most
/// [`MAX_SHADER_VALUES`].
pub fn validate(list: &[ShaderValue]) -> Result<(), String> {
    if list.len() > MAX_SHADER_VALUES {
        return Err(format!(
            "A project has at most {MAX_SHADER_VALUES} Shader Values."
        ));
    }
    let mut names = BTreeSet::new();
    for value in list {
        if !is_shader_name(&value.name) {
            return Err(format!(
                "Shader Value name {:?} is not valid; use up to 64 letters, digits and _, not starting with a digit, and no shader word.",
                value.name
            ));
        }
        if !names.insert(value.name.as_str()) {
            return Err(format!("Shader Value {:?} is listed twice.", value.name));
        }
        pack(
            &value.name,
            value.kind,
            &value.default[..value.kind.lanes()],
        )?;
    }
    Ok(())
}

/// Deserialize a list and check it, for `#[serde(deserialize_with)]`.
pub fn deserialize_checked<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<ShaderValue>, D::Error> {
    let list = Vec::<ShaderValue>::deserialize(deserializer)?;
    validate(&list).map_err(serde::de::Error::custom)?;
    Ok(list)
}

/// The project's Shader Values and what each holds now: one row of four
/// numbers per value, in the project's order, as the renderer uploads them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShaderValues {
    declared: Arc<[ShaderValue]>,
    rows: [[f32; 4]; MAX_SHADER_VALUES],
}

impl ShaderValues {
    /// Every value at its default. A list past the limit is cut to it.
    pub fn new(list: &[ShaderValue]) -> Self {
        let list = &list[..list.len().min(MAX_SHADER_VALUES)];
        let mut rows = [[0.0; 4]; MAX_SHADER_VALUES];
        for (row, value) in rows.iter_mut().zip(list) {
            *row = value.default;
        }
        Self {
            declared: list.into(),
            rows,
        }
    }

    pub fn declared(&self) -> &[ShaderValue] {
        &self.declared
    }

    pub fn is_empty(&self) -> bool {
        self.declared.is_empty()
    }

    pub fn rows(&self) -> &[[f32; 4]; MAX_SHADER_VALUES] {
        &self.rows
    }

    /// The row a name has, which is also its place in the project's list.
    pub fn index(&self, name: &str) -> Option<usize> {
        self.declared.iter().position(|value| value.name == name)
    }

    /// The numbers a value holds now.
    pub fn get(&self, index: usize) -> &[f32] {
        &self.rows[index][..self.declared[index].kind.lanes()]
    }

    /// Hold a row made by [`pack`].
    pub fn set(&mut self, index: usize, row: [f32; 4]) {
        self.rows[index] = row;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(name: &str, kind: ShaderValueKind, default: [f32; 4]) -> ShaderValue {
        ShaderValue {
            name: name.into(),
            kind,
            default,
        }
    }

    #[test]
    fn a_list_round_trips_with_only_the_numbers_its_kind_has() {
        let list = vec![
            value("wetness", ShaderValueKind::Number, [0.25, 0.0, 0.0, 0.0]),
            value("wind_at", ShaderValueKind::Vector2, [1.5, -2.0, 0.0, 0.0]),
            value("sun_tint", ShaderValueKind::Color, [1.0, 0.5, 0.25, 0.0]),
        ];
        let json = serde_json::to_string(&list).unwrap();
        assert_eq!(
            json,
            r#"[{"name":"wetness","type":"number","default":0.25},{"name":"wind_at","type":"vector2","default":[1.5,-2.0]},{"name":"sun_tint","type":"color","default":[1.0,0.5,0.25]}]"#
        );
        let read: Vec<ShaderValue> = serde_json::from_str(&json).unwrap();
        assert_eq!(read, list);
        validate(&read).unwrap();
        let values = ShaderValues::new(&read);
        assert_eq!(values.index("sun_tint"), Some(2));
        assert_eq!(values.get(1), [1.5, -2.0]);
        assert_eq!(values.rows()[2], [1.0, 0.5, 0.25, 0.0]);
        assert_eq!(values.rows()[7], [0.0; 4]);
    }

    #[test]
    fn bad_lists_are_refused_with_the_value_named() {
        let number = |name: &str| value(name, ShaderValueKind::Number, [0.0; 4]);
        for name in [
            "", "2wet", "wet ness", "é", "__x", "var", "shared", "surface", "a.b",
        ] {
            let error = validate(&[number(name)]).unwrap_err();
            assert!(error.contains(&format!("{name:?}")), "{error}");
        }
        let twice = validate(&[number("wet"), number("wet")]).unwrap_err();
        assert!(twice.contains("\"wet\" is listed twice"), "{twice}");
        let many: Vec<_> = (0..=MAX_SHADER_VALUES)
            .map(|index| number(&format!("v{index}")))
            .collect();
        assert!(validate(&many).unwrap_err().contains("at most 8"));
        assert!(validate(&many[..MAX_SHADER_VALUES]).is_ok());
        let endless = value("wet", ShaderValueKind::Number, [f32::NAN, 0.0, 0.0, 0.0]);
        assert!(validate(&[endless]).unwrap_err().contains("finite"));
        let short =
            serde_json::from_str::<ShaderValue>(r#"{"name":"sun","type":"color","default":[1,2]}"#)
                .unwrap_err()
                .to_string();
        assert!(
            short.contains("\"sun\" is a color of 3 numbers, not 2"),
            "{short}"
        );
    }
}
