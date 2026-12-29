//! What `on_predict` keeps and what **Host Decides** sends: a script's plain
//! `state` and one tick's input.
//!
//! Both are rounded the same way in every game before a script sees them,
//! so a step run again, here or on the host, starts from the same numbers:
//! numbers in a state to 32 bits, axes to four decimals.
use rot_scene::input::{ActionKind, ActionMap, ActionValue, ValidatedActionFrame};
use serde::de::Error as _;
use serde::ser::{SerializeMap, SerializeSeq};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value as Json;
use std::collections::BTreeMap;

use crate::net::MAX_SYNC_TRANSLATION;

/// Numbers, texts and Booleans a state holds, besides its place.
pub const MAX_STATE_VALUES: usize = 32;
/// Tables inside each other in a state, the state itself included.
pub const MAX_STATE_DEPTH: usize = 3;
/// A state's own fields as JSON. Its place is not counted, so moving an
/// object never makes its state too large; with the place, under 100 bytes
/// more, one always fits a datagram with its header.
pub const MAX_STATE_BYTES: usize = 500;
/// The most a transform may be turned about one axis, in radians.
const MAX_ROTATION: f32 = 10_000.0;
/// One text or key in a state.
pub const MAX_STATE_TEXT_BYTES: usize = 64;
/// The most ticks of input in one message.
pub const MAX_INPUT_TICKS: usize = 16;
/// The most actions that are not at rest in one tick's input.
pub const MAX_INPUT_ACTIONS: usize = 32;

/// How far apart two numbers of a state may be without a correction: a
/// place in units, a rotation in radians, any other number as it is.
const SAME: f32 = 0.005;

/// One value a script keeps in its state.
#[derive(Clone, Debug, PartialEq)]
pub enum Plain {
    Bool(bool),
    Number(f32),
    Text(String),
    /// Keys 1 to n.
    List(Vec<Plain>),
    Map(BTreeMap<String, Plain>),
}

impl Plain {
    /// A number as a state keeps it, or `None` when it is not finite there.
    pub(crate) fn number(value: f64) -> Option<Self> {
        round(value).map(Self::Number)
    }

    fn close(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Number(a), Self::Number(b)) => near(*a, *b),
            (Self::List(a), Self::List(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.close(b))
            }
            (Self::Map(a), Self::Map(b)) => maps_close(a, b),
            _ => self == other,
        }
    }

    fn read(value: &Json, depth: usize, values: &mut usize) -> Result<Self, String> {
        let plain = match value {
            Json::Bool(value) => Self::Bool(*value),
            Json::Number(value) => value
                .as_f64()
                .and_then(Self::number)
                .ok_or("a state holds a number that is too large")?,
            Json::String(text) if text.len() <= MAX_STATE_TEXT_BYTES => Self::Text(text.clone()),
            Json::String(_) => return Err("a state holds a text that is too long".into()),
            Json::Null => return Err("a state holds null".into()),
            Json::Array(_) | Json::Object(_) if depth >= MAX_STATE_DEPTH => {
                return Err("a state is nested too deep".into())
            }
            Json::Array(items) => {
                return items
                    .iter()
                    .map(|item| Self::read(item, depth + 1, values))
                    .collect::<Result<_, _>>()
                    .map(Self::List)
            }
            Json::Object(fields) => {
                return read_map(fields, depth + 1, values).map(Self::Map);
            }
        };
        *values += 1;
        if *values > MAX_STATE_VALUES {
            return Err("a state holds too many values".into());
        }
        Ok(plain)
    }
}

fn read_map(
    fields: &serde_json::Map<String, Json>,
    depth: usize,
    values: &mut usize,
) -> Result<BTreeMap<String, Plain>, String> {
    fields
        .iter()
        .map(|(key, value)| {
            if key.len() > MAX_STATE_TEXT_BYTES {
                return Err("a state has a key that is too long".to_owned());
            }
            Ok((key.clone(), Plain::read(value, depth, values)?))
        })
        .collect()
}

fn maps_close(a: &BTreeMap<String, Plain>, b: &BTreeMap<String, Plain>) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|((ka, a), (kb, b))| ka == kb && a.close(b))
}

fn near(a: f32, b: f32) -> bool {
    // A large number is as far off as its own last digits.
    (a - b).abs() <= SAME.max(a.abs().max(b.abs()) * 1.0e-6)
}

/// To 32 bits, with one zero; `None` when that is not finite.
fn round(value: f64) -> Option<f32> {
    let value = value as f32;
    value.is_finite().then_some(value + 0.0)
}

/// What one run of `on_predict` starts from and leaves: the object's place
/// and the script's own fields.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PredictState {
    /// The object's local position and Euler rotation, as in its transform.
    pub translation: [f32; 3],
    pub rotation: [f32; 3],
    pub own: BTreeMap<String, Plain>,
}

impl PredictState {
    pub fn at(translation: [f32; 3], rotation: [f32; 3]) -> Self {
        Self {
            translation: translation.map(|value| value + 0.0),
            rotation: rotation.map(|value| value + 0.0),
            own: BTreeMap::new(),
        }
    }

    /// Why no game may use this state, if there is a reason.
    pub fn check(&self) -> Result<(), String> {
        let placed = self
            .translation
            .iter()
            .all(|value| value.is_finite() && value.abs() <= MAX_SYNC_TRANSLATION);
        if !placed {
            return Err(format!(
                "translation must stay within {MAX_SYNC_TRANSLATION} units"
            ));
        }
        // As `Transform::validate` has it.
        let turned = self
            .rotation
            .iter()
            .all(|value| value.is_finite() && value.abs() <= MAX_ROTATION);
        if !turned {
            return Err(format!("rotation must stay within {MAX_ROTATION} radians"));
        }
        let bytes = serde_json::to_vec(&Fields(&self.own)).map_or(usize::MAX, |bytes| bytes.len());
        if bytes > MAX_STATE_BYTES {
            return Err(format!(
                "the state's own fields are larger than {MAX_STATE_BYTES} bytes"
            ));
        }
        Ok(())
    }

    /// Whether the two are the same but for differences too small to see.
    pub fn close(&self, other: &Self) -> bool {
        let same = |a: &[f32; 3], b: &[f32; 3]| a.iter().zip(b).all(|(a, b)| near(*a, *b));
        same(&self.translation, &other.translation)
            && same(&self.rotation, &other.rotation)
            && maps_close(&self.own, &other.own)
    }
}

/// `[[x, y, z], [x, y, z], {own fields}]`, the last left out when empty.
impl Serialize for PredictState {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut list = serializer.serialize_seq(None)?;
        list.serialize_element(&self.translation.map(Short))?;
        list.serialize_element(&self.rotation.map(Short))?;
        if !self.own.is_empty() {
            list.serialize_element(&Fields(&self.own))?;
        }
        list.end()
    }
}

impl<'de> Deserialize<'de> for PredictState {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let json = Json::deserialize(deserializer)?;
        let state = Self::read(&json).map_err(D::Error::custom)?;
        state.check().map_err(D::Error::custom)?;
        Ok(state)
    }
}

impl PredictState {
    fn read(json: &Json) -> Result<Self, String> {
        let shape = || "a state is a place, a rotation and its fields".to_owned();
        let vector = |value: &Json| -> Result<[f32; 3], String> {
            let items = value.as_array().filter(|items| items.len() == 3);
            let mut read = [0.0; 3];
            for (into, item) in read.iter_mut().zip(items.ok_or_else(shape)?) {
                *into = item.as_f64().and_then(round).ok_or_else(shape)?;
            }
            Ok(read)
        };
        let parts = json.as_array().ok_or_else(shape)?;
        let (translation, rotation, own) = match parts.as_slice() {
            [translation, rotation] => (translation, rotation, None),
            [translation, rotation, Json::Object(own)] => (translation, rotation, Some(own)),
            _ => return Err(shape()),
        };
        if own.is_some_and(|own| own.contains_key("translation") || own.contains_key("rotation")) {
            return Err(shape());
        }
        Ok(Self {
            translation: vector(translation)?,
            rotation: vector(rotation)?,
            own: own.map_or_else(|| Ok(BTreeMap::new()), |own| read_map(own, 1, &mut 0))?,
        })
    }
}

/// A 32-bit number in as few characters as say it exactly.
struct Short(f32);

impl Serialize for Short {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.0.fract() == 0.0 && self.0.abs() < 1.0e7 {
            serializer.serialize_i64(self.0 as i64)
        } else {
            serializer.serialize_f32(self.0)
        }
    }
}

struct Fields<'a>(&'a BTreeMap<String, Plain>);

impl Serialize for Fields<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (key, value) in self.0 {
            map.serialize_entry(key, value)?;
        }
        map.end()
    }
}

impl Serialize for Plain {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Bool(value) => serializer.serialize_bool(*value),
            Self::Number(value) => Short(*value).serialize(serializer),
            Self::Text(text) => serializer.serialize_str(text),
            Self::List(items) => serializer.collect_seq(items),
            Self::Map(fields) => Fields(fields).serialize(serializer),
        }
    }
}

/// One action in one tick's input.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InputValue {
    Button {
        held: bool,
        pressed: bool,
        released: bool,
    },
    Axis(f32),
    Axis2([f32; 2]),
}

/// One tick's input: every action that is not at rest, by its place in the
/// project's sorted list of actions, rising.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PredictInput(pub Vec<(u16, InputValue)>);

/// Four decimals, the same in the game that plays and on the host.
fn axis(value: f64) -> f32 {
    ((value * 1.0e4).round() / 1.0e4) as f32 + 0.0
}

impl PredictInput {
    /// This tick's actions, after control sets and processors.
    pub(crate) fn of(frame: &ValidatedActionFrame) -> Self {
        let mut values = Vec::new();
        for (index, (_, value)) in frame.iter().enumerate() {
            let value = match value {
                value if value.is_neutral() => continue,
                ActionValue::Button(button) => InputValue::Button {
                    held: button.held,
                    pressed: button.pressed,
                    released: button.released,
                },
                ActionValue::Axis1d { value } => InputValue::Axis(axis(*value)),
                ActionValue::Axis2d { x, y } => InputValue::Axis2([axis(*x), axis(*y)]),
                ActionValue::Keys(_)
                | ActionValue::Pads(_)
                | ActionValue::Commands { .. }
                | ActionValue::Device { .. }
                | ActionValue::Touches { .. } => continue,
            };
            if values.len() < MAX_INPUT_ACTIONS {
                values.push((index as u16, value));
            }
        }
        Self(values)
    }

    /// Whether every value is one its action can have.
    pub(crate) fn fits(&self, actions: &ActionMap) -> bool {
        let mut last = None;
        self.0.len() <= MAX_INPUT_ACTIONS
            && self.0.iter().all(|(index, value)| {
                let rising = last.is_none_or(|last| last < *index);
                last = Some(*index);
                rising
                    && actions
                        .values()
                        .nth(usize::from(*index))
                        .is_some_and(|action| {
                            let [x, y] = action.processors.factors().map(f64::abs);
                            in_range(&action.kind, value, x, y)
                        })
            })
    }

    pub(crate) fn get(&self, index: usize) -> Option<InputValue> {
        self.0
            .iter()
            .find(|(at, _)| usize::from(*at) == index)
            .map(|(_, value)| *value)
    }
}

/// Keys and sticks reach their Scale and no further; mouse motion has no
/// end, so any finite distance will do.
fn in_range(kind: &ActionKind, value: &InputValue, x: f64, y: f64) -> bool {
    let within = |value: f32, most: f64, mouse: bool| {
        value.is_finite() && (mouse || f64::from(value.abs()) <= most + 1.0e-4)
    };
    match (kind, value) {
        (ActionKind::Button { .. }, InputValue::Button { .. }) => true,
        (ActionKind::Axis1d { mouse, .. }, InputValue::Axis(value)) => {
            within(*value, x, mouse.is_some())
        }
        (ActionKind::Axis2d { mouse, .. }, InputValue::Axis2([vx, vy])) => {
            let length = |value: f32, most: f64| {
                if most > 0.0 {
                    f64::from(value) / most
                } else {
                    0.0
                }
            };
            within(*vx, x, *mouse)
                && within(*vy, y, *mouse)
                && (*mouse || length(*vx, x).hypot(length(*vy, y)) <= 1.0 + 2.0e-4)
        }
        _ => false,
    }
}

/// `[index, value]`: a button as a text of the sum of 1 held, 2 pressed and
/// 4 released, an axis as a number and a 2D axis as `[x, y]`.
struct Action((u16, InputValue));

impl Serialize for Action {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let (index, value) = self.0;
        let mut pair = serializer.serialize_seq(Some(2))?;
        pair.serialize_element(&index)?;
        match value {
            InputValue::Button {
                held,
                pressed,
                released,
            } => pair.serialize_element(
                &(u8::from(held) + 2 * u8::from(pressed) + 4 * u8::from(released)).to_string(),
            )?,
            InputValue::Axis(value) => pair.serialize_element(&Short(value))?,
            InputValue::Axis2(value) => pair.serialize_element(&value.map(Short))?,
        }
        pair.end()
    }
}

/// Inputs of consecutive ticks as a message carries them: runs of equal
/// ones, each `[ticks, [index, value], ...]`.
#[derive(Clone, Debug, PartialEq)]
pub struct InputRuns(pub Vec<PredictInput>);

impl Serialize for InputRuns {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        struct Run<'a>(usize, &'a PredictInput);
        impl Serialize for Run<'_> {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                let mut run = serializer.serialize_seq(None)?;
                run.serialize_element(&self.0)?;
                for action in &self.1 .0 {
                    run.serialize_element(&Action(*action))?;
                }
                run.end()
            }
        }
        serializer.collect_seq(
            self.0
                .chunk_by(PartialEq::eq)
                .map(|run| Run(run.len(), &run[0])),
        )
    }
}

impl InputRuns {
    /// Inputs from another game, or `None` when they are not what one sends.
    /// What each action allows is checked where the actions are known.
    pub fn read(json: &Json) -> Option<Self> {
        let mut inputs = Vec::new();
        for run in json.as_array()? {
            let [ticks, actions @ ..] = run.as_array()?.as_slice() else {
                return None;
            };
            let ticks = usize::try_from(ticks.as_u64()?).ok()?;
            let room = MAX_INPUT_TICKS - inputs.len();
            if ticks == 0 || ticks > room || actions.len() > MAX_INPUT_ACTIONS {
                return None;
            }
            let input = PredictInput(actions.iter().map(read_action).collect::<Option<_>>()?);
            inputs.extend(std::iter::repeat_n(input, ticks));
        }
        (!inputs.is_empty()).then_some(Self(inputs))
    }
}

fn read_action(json: &Json) -> Option<(u16, InputValue)> {
    let [index, value] = json.as_array()?.as_slice() else {
        return None;
    };
    let index = u16::try_from(index.as_u64()?).ok()?;
    let value = match value {
        Json::String(button) => {
            let bits = button.parse::<u8>().ok().filter(|bits| *bits < 8)?;
            InputValue::Button {
                held: bits & 1 != 0,
                pressed: bits & 2 != 0,
                released: bits & 4 != 0,
            }
        }
        Json::Number(value) => InputValue::Axis(round(value.as_f64()?)?),
        Json::Array(pair) => {
            let [x, y] = pair.as_slice() else {
                return None;
            };
            InputValue::Axis2([round(x.as_f64()?)?, round(y.as_f64()?)?])
        }
        _ => return None,
    };
    Some((index, value))
}
