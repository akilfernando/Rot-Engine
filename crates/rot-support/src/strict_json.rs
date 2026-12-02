//! Reject duplicate JSON object keys before converting into typed/versioned DTOs.
use serde::de::{DeserializeSeed, Error, MapAccess, SeqAccess, Visitor};
use serde::Deserializer;
use serde_json::Value;
use std::fmt;

#[derive(Clone, Copy, Default)]
struct UniqueValue {
    limited_field: Option<(&'static str, usize)>,
    sequence_limit: Option<usize>,
}

impl<'de> DeserializeSeed<'de> for UniqueValue {
    type Value = Value;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
        deserializer.deserialize_any(self)
    }
}
impl<'de> Visitor<'de> for UniqueValue {
    type Value = Value;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("JSON without duplicate object keys")
    }
    fn visit_bool<E: Error>(self, v: bool) -> Result<Self::Value, E> {
        Ok(v.into())
    }
    fn visit_i64<E: Error>(self, v: i64) -> Result<Self::Value, E> {
        Ok(v.into())
    }
    fn visit_u64<E: Error>(self, v: u64) -> Result<Self::Value, E> {
        Ok(v.into())
    }
    fn visit_f64<E: Error>(self, v: f64) -> Result<Self::Value, E> {
        serde_json::Number::from_f64(v)
            .map(Value::Number)
            .ok_or_else(|| E::custom("nonfinite JSON number"))
    }
    fn visit_str<E: Error>(self, v: &str) -> Result<Self::Value, E> {
        Ok(v.into())
    }
    fn visit_string<E: Error>(self, v: String) -> Result<Self::Value, E> {
        Ok(v.into())
    }
    fn visit_unit<E: Error>(self) -> Result<Self::Value, E> {
        Ok(Value::Null)
    }
    fn visit_none<E: Error>(self) -> Result<Self::Value, E> {
        self.visit_unit()
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let mut values = Vec::new();
        let entry = Self {
            sequence_limit: None,
            ..self
        };
        while let Some(value) = seq.next_element_seed(entry)? {
            if self.sequence_limit == Some(values.len()) {
                return Err(A::Error::custom("JSON array exceeds its entry limit"));
            }
            values.push(value);
        }
        Ok(Value::Array(values))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut values = serde_json::Map::new();
        while let Some(key) = map.next_key::<String>()? {
            if values.contains_key(&key) {
                return Err(A::Error::custom(format!("duplicate JSON key {key}")));
            }
            let field = Self {
                sequence_limit: self
                    .limited_field
                    .filter(|(name, _)| *name == key)
                    .map(|(_, limit)| limit),
                ..self
            };
            values.insert(key, map.next_value_seed(field)?);
        }
        Ok(Value::Object(values))
    }
}

pub fn parse(bytes: &[u8]) -> Result<Value, serde_json::Error> {
    parse_deserializer(serde_json::Deserializer::from_slice(bytes))
}

pub fn parse_deserializer<'de>(
    deserializer: serde_json::Deserializer<impl serde_json::de::Read<'de>>,
) -> Result<Value, serde_json::Error> {
    parse_with(deserializer, UniqueValue::default())
}

/// Reject oversized arrays for the named field before building a full JSON tree.
pub fn parse_deserializer_with_array_limit<'de>(
    deserializer: serde_json::Deserializer<impl serde_json::de::Read<'de>>,
    field: &'static str,
    limit: usize,
) -> Result<Value, serde_json::Error> {
    parse_with(
        deserializer,
        UniqueValue {
            limited_field: Some((field, limit)),
            sequence_limit: None,
        },
    )
}

fn parse_with<'de>(
    mut deserializer: serde_json::Deserializer<impl serde_json::de::Read<'de>>,
    visitor: UniqueValue,
) -> Result<Value, serde_json::Error> {
    let value = visitor.deserialize(&mut deserializer)?;
    deserializer.end()?;
    Ok(value)
}
