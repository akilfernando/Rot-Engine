//! Properties are evaluated by Lua. Source tokens only recover the order of
//! named fields in a literal, which Lua's table iteration does not preserve.

use std::borrow::Cow;
use std::collections::BTreeMap;

use mlua::{Lua, Table, Value};
use rot_scene::component_scene::ScriptFile;
use rot_scene::{PropertyValue, SoundRef};

use crate::{Diagnostic, DiagnosticCode, Engine, Limits, Phase};

#[path = "script_layout.rs"]
mod script_layout;
pub use script_layout::{
    LayoutGroup, LayoutItem, LayoutRow, LayoutText, PropertyLayout, ShowIf,
    MAX_LAYOUT_HEADING_CHARS, MAX_LAYOUT_LINE, MAX_LAYOUT_ROWS, MAX_LAYOUT_TEXT_BYTES,
    MAX_LAYOUT_TIP_BYTES,
};

/// What a declaration adds to its default value: a range for a number or a
/// set of options for a text. It is read from the script and never saved.
#[derive(Clone, Debug, PartialEq)]
pub enum PropertyHint {
    /// `speed = { 5, min = 0, max = 10 }`: a number from `min` to `max`.
    Range { min: f64, max: f64 },
    /// `mode = { "walk", options = { "walk", "run" } }`: one of these texts.
    Options(Vec<String>),
    /// `wave = { group = { count = 3, delay = 0.5 } }`: the fields in the
    /// order the file writes them, and the ranges or options they add.
    Group {
        order: Vec<String>,
        hints: BTreeMap<String, PropertyHint>,
    },
}

/// Hints by field name, beside the declared defaults.
pub type PropertyHints = BTreeMap<String, PropertyHint>;

/// Most options a text choice declares.
pub const MAX_PROPERTY_OPTIONS: usize = 64;

impl PropertyHint {
    /// The value as the script reads it: a number outside the range is
    /// clamped, and a text not among the options is stale (`None`).
    pub fn fit<'a>(&self, value: &'a PropertyValue) -> Option<Cow<'a, PropertyValue>> {
        match (self, value) {
            (Self::Range { min, max }, PropertyValue::Number(number))
                if !(*min..=*max).contains(number) =>
            {
                Some(Cow::Owned(PropertyValue::Number(number.clamp(*min, *max))))
            }
            (Self::Options(options), PropertyValue::Text(text)) if !options.contains(text) => None,
            _ => Some(Cow::Borrowed(value)),
        }
    }

    /// The hint of one field of a group.
    pub fn field(&self, name: &str) -> Option<&PropertyHint> {
        match self {
            Self::Group { hints, .. } => hints.get(name),
            _ => None,
        }
    }

    /// Whether a value being set fits as it is, without clamping.
    pub fn allows(&self, value: &PropertyValue) -> bool {
        match (self, value) {
            (Self::Range { min, max }, PropertyValue::Number(number)) => {
                (*min..=*max).contains(number)
            }
            (Self::Options(options), PropertyValue::Text(text)) => options.contains(text),
            (Self::Group { hints, .. }, PropertyValue::Group(fields)) => fields
                .iter()
                .all(|(name, value)| hints.get(name).is_none_or(|hint| hint.allows(value))),
            _ => true,
        }
    }

    /// What a value must be, for a refusal: `a number from 0 to 10` or
    /// `one of "walk", "run"`.
    pub fn describe(&self) -> String {
        match self {
            Self::Range { min, max } => format!("a number from {min} to {max}"),
            Self::Options(options) => format!(
                "one of {}",
                options
                    .iter()
                    .map(|option| format!("{option:?}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Self::Group { order, .. } => format!("a group of {}", order.join(", ")),
        }
    }
}

/// The value a script, the Inspector and MCP use for a declared field. A
/// saved value of another kind, or a text no longer among the options, is
/// stale: `None`, and the default applies. A saved number outside the range
/// is clamped; the saved value itself is left alone.
///
/// A group reads field by field: each declared field takes its saved value
/// under these rules or its default, and a saved field the script no
/// longer declares is left out.
pub fn fitted_property<'a>(
    saved: Option<&'a PropertyValue>,
    default: &PropertyValue,
    hint: Option<&PropertyHint>,
) -> Option<Cow<'a, PropertyValue>> {
    let saved = saved.filter(|value| value.same_kind(default))?;
    if let (PropertyValue::Group(declared), PropertyValue::Group(fields)) = (default, saved) {
        let merged = declared
            .iter()
            .map(|(name, default)| {
                let value = fitted_property(
                    fields.get(name),
                    default,
                    hint.and_then(|hint| hint.field(name)),
                )
                .map_or_else(|| default.clone(), Cow::into_owned);
                (name.clone(), value)
            })
            .collect();
        return Some(Cow::Owned(PropertyValue::Group(merged)));
    }
    match hint {
        Some(hint) => hint.fit(saved),
        None => Some(Cow::Borrowed(saved)),
    }
}

/// A script's declared properties: the fields in the order the file writes
/// them with their defaults, and the range or options some of them add.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScriptProperties {
    pub fields: Vec<(String, PropertyValue)>,
    pub hints: PropertyHints,
    /// The module's `layout` list, when it has a valid one.
    pub layout: Option<PropertyLayout>,
    /// Why the module's `layout` was set aside; the fields then show in
    /// declaration order.
    pub layout_warning: Option<String>,
}

impl ScriptProperties {
    pub fn hint(&self, name: &str) -> Option<&PropertyHint> {
        self.hints.get(name)
    }

    /// The fields in the order the Inspector draws them, with their layout
    /// row when the script has a layout.
    pub fn rows(&self) -> Vec<(usize, Option<&LayoutRow>)> {
        match &self.layout {
            Some(layout) => layout
                .rows
                .iter()
                .map(|row| (row.field, Some(row)))
                .collect(),
            None => (0..self.fields.len()).map(|field| (field, None)).collect(),
        }
    }

    /// Whether a row's condition, if any, holds for these saved values.
    pub fn shown(&self, row: &LayoutRow, saved: &BTreeMap<String, PropertyValue>) -> bool {
        self.condition(row)
            .is_none_or(|show_if| show_if.holds(&self.fields, &self.hints, saved))
    }

    /// The condition that applies to a row: its own or its group's.
    pub fn condition<'a>(&'a self, row: &'a LayoutRow) -> Option<&'a ShowIf> {
        self.layout
            .as_ref()
            .and_then(|layout| layout.condition(row))
    }

    /// Whether the layout shows this field without letting it be edited.
    pub fn read_only(&self, field: usize) -> bool {
        self.layout
            .as_ref()
            .is_some_and(|layout| layout.read_only(field))
    }

    /// Whether a note or label's condition, if any, holds for these values.
    pub fn text_shown(&self, text: &LayoutText, saved: &BTreeMap<String, PropertyValue>) -> bool {
        self.layout
            .as_ref()
            .and_then(|layout| layout.text_condition(text))
            .is_none_or(|show_if| show_if.holds(&self.fields, &self.hints, saved))
    }

    /// Whether a group's own condition, if any, holds for these values.
    pub fn group_shown(&self, group: usize, saved: &BTreeMap<String, PropertyValue>) -> bool {
        self.layout
            .as_ref()
            .and_then(|layout| layout.groups.get(group))
            .and_then(|group| group.show_if.as_ref())
            .is_none_or(|show_if| show_if.holds(&self.fields, &self.hints, saved))
    }
}

/// Declared defaults by name, with their hints.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Defaults {
    pub(super) values: BTreeMap<String, PropertyValue>,
    pub(super) hints: PropertyHints,
}

pub(super) fn defaults(module: &Table) -> mlua::Result<Option<Defaults>> {
    let table: Option<Table> = module.raw_get("properties")?;
    table
        .map(|table| declared(table, "script property", rot_scene::MAX_PROPERTIES))
        .transpose()
}

/// Read a table of fields with the Script property rules: each field's
/// default value gives its type. `noun` names a field in errors.
pub(super) fn declared(table: Table, noun: &str, limit: usize) -> mlua::Result<Defaults> {
    let invalid = |name: &str| invalid(noun, name);
    let mut defaults = Defaults::default();
    for field in table.pairs::<mlua::LuaString, Value>() {
        let (name, value) = field?;
        let name = name.to_str()?.to_owned();
        rot_scene::validate_id(&name)
            .map_err(|error| mlua::Error::runtime(format!("{noun} {name:?}: {error}")))?;
        let value = match value {
            Value::Number(value) => PropertyValue::Number(value),
            Value::Integer(value) => PropertyValue::Number(value as f64),
            Value::Boolean(value) => PropertyValue::Bool(value),
            Value::String(value) => match value.to_str()?.as_ref() {
                "object" => PropertyValue::ObjectRef(None),
                "asset" => PropertyValue::AssetRef(None),
                "prefab" => PropertyValue::PrefabRef(None),
                "scene" => PropertyValue::SceneRef(None),
                "sound" => PropertyValue::SoundRef(SoundRef {
                    asset_id: None,
                    gain: 1.0,
                    playback: Default::default(),
                }),
                value => PropertyValue::Text(value.into()),
            },
            Value::Table(table) if curve_declared(&table)? => curve(&table, noun, &name)?,
            Value::Table(table) if group_declared(&table)? => {
                let (value, hint) = group(&table, noun, &name)?;
                defaults.hints.insert(name.clone(), hint);
                value
            }
            Value::Table(table) => match hinted(&table, noun, &name)? {
                Some((value, hint)) => {
                    defaults.hints.insert(name.clone(), hint);
                    value
                }
                None => table_value(&table)?.ok_or_else(|| invalid(&name))?,
            },
            _ => return Err(invalid(&name)),
        };
        value
            .validate()
            .map_err(|error| mlua::Error::runtime(format!("{noun} {name:?}: {error}")))?;
        defaults.values.insert(name, value);
        if defaults.values.len() > limit {
            return Err(mlua::Error::runtime(format!("{noun} limit exceeded")));
        }
    }
    Ok(defaults)
}

fn invalid(noun: &str, name: &str) -> mlua::Error {
    mlua::Error::runtime(format!(
        "{noun} {name:?} needs a number, Boolean, string, three-number vector or list of strings, \
         or a list of numbers written {{ \"number\", 1, 2 }}; {RANGE_FORM}, {CHOICE_FORM}, \
         {CURVE_FORM}"
    ))
}

const GROUP_FORM: &str = "a group { group = { count = 3, delay = 0.5 } }";

fn group_declared(table: &Table) -> mlua::Result<bool> {
    Ok(!table.raw_get::<Value>("group")?.is_nil())
}

/// `{ group = { count = 3, delay = 0.5, prefab = "prefab" } }`: 1 to 16
/// named fields, each declared as a property is, other than a group.
fn group(table: &Table, noun: &str, name: &str) -> mlua::Result<(PropertyValue, PropertyHint)> {
    let error =
        |problem: &str| mlua::Error::runtime(format!("{noun} {name:?} {problem}; {GROUP_FORM}"));
    for pair in table.pairs::<Value, Value>() {
        let key = match pair?.0 {
            Value::String(key) if key == "group" => continue,
            Value::String(key) => format!("the key {:?}", key.to_string_lossy()),
            _ => "a list entry".into(),
        };
        return Err(error(&format!("has {key} beside group")));
    }
    let Value::Table(fields) = table.raw_get::<Value>("group")? else {
        return Err(error("needs a table of named fields"));
    };
    let count = fields.pairs::<Value, Value>().count();
    if !(1..=rot_scene::MAX_GROUP_FIELDS).contains(&count) {
        return Err(error(&format!(
            "needs 1 to {} fields",
            rot_scene::MAX_GROUP_FIELDS
        )));
    }
    if fields.raw_len() > 0 {
        return Err(error("needs named fields, not a list"));
    }
    let inner = declared(
        fields,
        &format!("{noun} {name:?} field"),
        rot_scene::MAX_GROUP_FIELDS,
    )?;
    if let Some(field) = inner
        .values
        .iter()
        .find_map(|(field, value)| matches!(value, PropertyValue::Group(_)).then_some(field))
    {
        return Err(error(&format!(
            "field {field:?} is a group; a group cannot hold a group"
        )));
    }
    let order = inner.values.keys().cloned().collect();
    Ok((
        PropertyValue::Group(inner.values),
        PropertyHint::Group {
            order,
            hints: inner.hints,
        },
    ))
}

const CURVE_FORM: &str =
    "a curve { curve = \"ease_out\" } or { curve = { { 0, 0, \"ease_in\" }, { 1, 1 } } }";

fn curve_declared(table: &Table) -> mlua::Result<bool> {
    Ok(!table.raw_get::<Value>("curve")?.is_nil())
}

/// `{ curve = "ease_out" }`, a preset, or `{ curve = { { 0, 0, "ease_in" },
/// { 1, 1 } } }`: keys of a time, a value and an optional ease word, which
/// shapes the stretch to the next key. Times must rise from key to key.
fn curve(table: &Table, noun: &str, name: &str) -> mlua::Result<PropertyValue> {
    let error =
        |problem: &str| mlua::Error::runtime(format!("{noun} {name:?} {problem}; {CURVE_FORM}"));
    for pair in table.pairs::<Value, Value>() {
        let key = match pair?.0 {
            Value::String(key) if key == "curve" => continue,
            Value::String(key) => format!("the key {:?}", key.to_string_lossy()),
            _ => "a list entry".into(),
        };
        return Err(error(&format!("has {key} beside curve")));
    }
    let keys = match table.raw_get::<Value>("curve")? {
        Value::String(word) => {
            let word = word.to_string_lossy();
            let Some(preset) = rot_scene::CurvePreset::from_name(&word) else {
                let presets = rot_scene::CurvePreset::ALL.map(|preset| preset.name());
                return Err(error(&format!(
                    "names no preset {word:?}: use one of {}",
                    presets.join(", ")
                )));
            };
            return Ok(PropertyValue::Curve(preset.curve()));
        }
        Value::Table(keys) => keys,
        _ => return Err(error("needs a preset name or a list of keys")),
    };
    let length = keys.raw_len();
    if keys.pairs::<Value, Value>().count() != length {
        return Err(error("needs a list of keys"));
    }
    if !(1..=rot_scene::MAX_CURVE_KEYS).contains(&length) {
        return Err(error(&format!(
            "needs 1 to {} keys",
            rot_scene::MAX_CURVE_KEYS
        )));
    }
    let number = |value: Value| match value {
        Value::Integer(value) => Some(value as f64),
        Value::Number(value) => Some(value),
        _ => None,
    };
    let mut parsed = Vec::with_capacity(length);
    for index in 1..=length {
        let bad = || {
            error(&format!(
                "key {index} needs a time, a value and an optional ease"
            ))
        };
        let Value::Table(key) = keys.raw_get::<Value>(index)? else {
            return Err(bad());
        };
        let entries = key.raw_len();
        if !(2..=3).contains(&entries) || key.pairs::<Value, Value>().count() != entries {
            return Err(bad());
        }
        let (Some(time), Some(value)) = (number(key.raw_get(1)?), number(key.raw_get(2)?)) else {
            return Err(bad());
        };
        let ease = match key.raw_get::<Value>(3)? {
            Value::Nil => rot_scene::CurveEase::Linear,
            Value::String(word) => {
                let word = word.to_string_lossy();
                rot_scene::CurveEase::from_name(&word).ok_or_else(|| {
                    let eases = rot_scene::CurveEase::ALL.map(|ease| ease.name());
                    error(&format!(
                        "key {index} has no ease {word:?}: use one of {}",
                        eases.join(", ")
                    ))
                })?
            }
            _ => return Err(bad()),
        };
        parsed.push(rot_scene::CurveKey::new(time, value, ease));
    }
    let value = PropertyValue::Curve(rot_scene::Curve { keys: parsed });
    value.validate().map_err(|problem| match problem {
        rot_scene::SceneError::Invalid(reason) => {
            error(reason.strip_prefix("property curve ").unwrap_or(&reason))
        }
        other => error(&other.to_string()),
    })?;
    Ok(value)
}

const RANGE_FORM: &str = "a range is written { 5, min = 0, max = 10 }";
const CHOICE_FORM: &str = "a choice { \"walk\", options = { \"walk\", \"run\" } }";

/// `{ 5, min = 0, max = 10 }` or `{ "walk", options = { "walk", "run" } }`.
/// A table without min, max or options is a vector or a list (`None`);
/// [`table_value`] refuses any other named key.
fn hinted(
    table: &Table,
    noun: &str,
    name: &str,
) -> mlua::Result<Option<(PropertyValue, PropertyHint)>> {
    let mut keys = Vec::new();
    let mut positional = 0;
    for pair in table.pairs::<Value, Value>() {
        match pair?.0 {
            Value::String(key) => keys.push(key.to_string_lossy()),
            _ => positional += 1,
        }
    }
    let has = |key: &str| keys.iter().any(|named| named == key);
    let (range, choice) = (has("min") || has("max"), has("options"));
    if !range && !choice {
        return Ok(None);
    }
    let error = |problem: &str| {
        let form = if range { RANGE_FORM } else { CHOICE_FORM };
        mlua::Error::runtime(format!("{noun} {name:?} {problem}; {form}"))
    };
    if range && choice {
        return Err(mlua::Error::runtime(format!(
            "{noun} {name:?} has either min and max or options; {RANGE_FORM}, {CHOICE_FORM}"
        )));
    }
    if let Some(key) = keys
        .iter()
        .find(|key| !matches!(key.as_str(), "min" | "max" | "options"))
    {
        return Err(error(&format!("has an unknown key {key:?}")));
    }
    let first = table.raw_get::<Value>(1)?;
    if positional != 1 || first.is_nil() {
        return Err(error(if range {
            "needs one default number before min and max, and no list"
        } else {
            "needs one default text before options, and no list"
        }));
    }
    if range {
        let number = |value: Value| match value {
            Value::Integer(value) => Some(value as f64),
            Value::Number(value) => Some(value),
            _ => None,
        };
        if !(has("min") && has("max")) {
            return Err(error("needs both min and max"));
        }
        let (Some(default), Some(min), Some(max)) = (
            number(first),
            number(table.raw_get("min")?),
            number(table.raw_get("max")?),
        ) else {
            return Err(error("needs numbers for its default, min and max"));
        };
        if ![default, min, max].iter().all(|value| value.is_finite()) {
            return Err(error("needs finite numbers"));
        }
        if min >= max {
            return Err(error("needs min less than max"));
        }
        if !(min..=max).contains(&default) {
            return Err(error("needs its default from min to max"));
        }
        return Ok(Some((
            PropertyValue::Number(default),
            PropertyHint::Range { min, max },
        )));
    }
    let Value::String(default) = first else {
        return Err(error("needs a default text"));
    };
    let default = default.to_str()?.to_owned();
    let Value::Table(list) = table.raw_get::<Value>("options")? else {
        return Err(error("needs a list of options"));
    };
    let length = list.raw_len();
    if list.pairs::<Value, Value>().count() != length {
        return Err(error("needs a list of options"));
    }
    if !(1..=MAX_PROPERTY_OPTIONS).contains(&length) {
        return Err(error(&format!("needs 1 to {MAX_PROPERTY_OPTIONS} options")));
    }
    let mut options = Vec::with_capacity(length);
    for index in 1..=length {
        let Value::String(option) = list.raw_get::<Value>(index)? else {
            return Err(error("needs options that are texts"));
        };
        let option = option.to_str()?.to_owned();
        if option.is_empty() || option.len() > rot_scene::MAX_PROPERTY_TEXT_BYTES {
            return Err(error(&format!(
                "needs options of 1 to {} bytes",
                rot_scene::MAX_PROPERTY_TEXT_BYTES
            )));
        }
        if options.contains(&option) {
            return Err(error(&format!("lists the option {option:?} twice")));
        }
        options.push(option);
    }
    if !options.contains(&default) {
        return Err(error(&format!(
            "needs its default {default:?} among the options"
        )));
    }
    Ok(Some((
        PropertyValue::Text(default),
        PropertyHint::Options(options),
    )))
}

/// The word that starts a list of numbers: `{ "number", 1, 2, 3 }`. Three
/// bare numbers stay a vector, so a list of numbers always says so.
pub const NUMBER_LIST_WORD: &str = "number";

/// A table declares a vector or a list. Its entries must be indexed from 1
/// without gaps and with no other keys.
/// - `{ 1, 2, 3 }`: three numbers are a vector, as before.
/// - `{ "number", 1, 2 }`: the word "number" then numbers is a list of
///   those numbers; `{ "number" }` is an empty one.
/// - `{ "object" }`, `{ "asset" }`, `{ "prefab" }`, `{ "scene" }`: one
///   reference word alone is an empty list of that kind of reference.
/// - `{ "a", "b" }`: one or more strings are a list of text.
fn reference_list(word: &mlua::LuaString) -> Option<PropertyValue> {
    Some(match &*word.as_bytes() {
        b"object" => PropertyValue::ObjectList(Vec::new()),
        b"asset" => PropertyValue::AssetList(Vec::new()),
        b"prefab" => PropertyValue::PrefabList(Vec::new()),
        b"scene" => PropertyValue::SceneList(Vec::new()),
        _ => return None,
    })
}

fn table_value(table: &Table) -> mlua::Result<Option<PropertyValue>> {
    let length = table.raw_len();
    if length == 0 || table.pairs::<Value, Value>().count() != length {
        return Ok(None);
    }
    let mut entries = Vec::with_capacity(length);
    for index in 1..=length {
        match table.raw_get::<Value>(index)? {
            Value::Nil => return Ok(None),
            value => entries.push(value),
        }
    }
    let number = |value: &Value| match *value {
        Value::Integer(value) => Some(value as f64),
        Value::Number(value) => Some(value),
        _ => None,
    };
    Ok(match &entries[0] {
        Value::String(word) if *word == NUMBER_LIST_WORD => entries[1..]
            .iter()
            .map(number)
            .collect::<Option<Vec<_>>>()
            .map(PropertyValue::NumberList),
        Value::String(word) if length == 1 && reference_list(word).is_some() => {
            reference_list(word)
        }
        Value::String(_) => entries
            .iter()
            .map(|entry| match entry {
                Value::String(text) => text.to_str().ok().map(|text| String::from(&*text)),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()
            .map(PropertyValue::TextList),
        _ if length == 3 => entries
            .iter()
            .map(number)
            .collect::<Option<Vec<_>>>()
            .map(|axes| PropertyValue::Vec3([axes[0], axes[1], axes[2]])),
        _ => None,
    })
}

/// Discover properties using the same sandbox and require rules as Play.
/// Use a separate VM so evaluation cannot change a running game's state.
pub fn inspect_script_properties(
    file: &ScriptFile,
    modules: BTreeMap<String, ScriptFile>,
) -> Result<Option<ScriptProperties>, Diagnostic> {
    // Start the budget before evaluating the untrusted project file.
    let mut engine = Engine::new(Limits::default())?;
    engine.project_modules.borrow_mut().files = modules;
    engine.begin()?;
    let main = engine.compile_lua(&file.asset_id, &file.text)?;
    let evaluate = || -> mlua::Result<Option<ScriptProperties>> {
        let environment = engine.component_cache.new_environment(&engine.lua)?;
        crate::lua_modules::install_require(
            &engine.lua,
            &environment,
            &file.path,
            &engine.project_modules,
            &engine.component_cache,
        )?;
        main.set_environment(environment)?;
        let module = main.call::<Table>(())?;
        let Some(defaults) = defaults(&module)? else {
            return Ok(None);
        };
        let fields = ordered(&engine.lua, &file.text, "properties", defaults.values);
        let mut hints = defaults.hints;
        for (name, hint) in &mut hints {
            if let PropertyHint::Group { order, .. } = hint {
                *order = group_order(&engine.lua, &file.text, name, std::mem::take(order));
            }
        }
        // A bad layout never hides a field: the fields keep their
        // declaration order and the problem is reported beside them.
        let (layout, layout_warning) = match script_layout::layout(&module, &fields, &hints) {
            Ok(layout) => (layout, None),
            Err(warning) => (None, Some(warning)),
        };
        Ok(Some(ScriptProperties {
            fields,
            hints,
            layout,
            layout_warning,
        }))
    };
    evaluate().map_err(|error| engine.error(error, Phase::Module, DiagnosticCode::Runtime))
}

/// The fields in the order the `key = { ... }` literal in `source` writes
/// them. Fields built in code follow in name order.
pub(super) fn ordered(
    lua: &Lua,
    source: &str,
    key: &str,
    mut values: BTreeMap<String, PropertyValue>,
) -> Vec<(String, PropertyValue)> {
    let tokens: Vec<_> = crate::lua_source_tokens(source).collect();
    let mut fields = Vec::with_capacity(values.len());
    for (index, token) in tokens.iter().enumerate() {
        let opening = match *token {
            token if token == key && tokens.get(index + 1..index + 3) == Some(&["=", "{"]) => {
                index + 3
            }
            "[" if tokens
                .get(index + 1)
                .is_some_and(|token| literal(lua, token).as_deref() == Some(key))
                && tokens.get(index + 2..index + 5) == Some(&["]", "=", "{"]) =>
            {
                index + 5
            }
            _ => continue,
        };
        scan_fields(lua, &tokens[opening..], &mut values, &mut fields);
    }
    // Programmatically constructed fields have no source declaration order.
    fields.extend(values);
    fields
}

/// Move the fields a table literal's outer level names, in its order, from
/// `values` to `fields`. `tokens` starts after the literal's `{`.
fn scan_fields<T>(
    lua: &Lua,
    tokens: &[&str],
    values: &mut BTreeMap<String, T>,
    fields: &mut Vec<(String, T)>,
) {
    // Expressions inside a field can contain table literals, argument lists
    // and bracketed expressions. Only keys at the outer field level count.
    let mut nested = 0;
    let mut new_field = true;
    for (offset, &token) in tokens.iter().enumerate() {
        let rest = &tokens[offset..];
        if new_field {
            let name = if rest.get(1) == Some(&"=") {
                Some(token.to_owned())
            } else if token == "[" && rest.get(2..4) == Some(&["]", "="]) {
                literal(lua, rest[1])
            } else {
                None
            };
            if let Some(name) = name {
                if let Some(value) = values.remove(&name) {
                    fields.push((name, value));
                }
            }
        }
        new_field = false;
        match token {
            "}" if nested == 0 => break,
            "{" | "(" | "[" | "function" => nested += 1,
            "}" | ")" | "]" | "end" if nested > 0 => nested -= 1,
            "," | ";" if nested == 0 => new_field = true,
            _ => {}
        }
    }
}

/// A group's fields in the order `name = { group = { ... } }` writes them
/// in `source`; fields built in code follow in name order.
fn group_order(lua: &Lua, source: &str, name: &str, order: Vec<String>) -> Vec<String> {
    let tokens: Vec<_> = crate::lua_source_tokens(source).collect();
    let mut left: BTreeMap<String, ()> = order.into_iter().map(|field| (field, ())).collect();
    let mut fields = Vec::with_capacity(left.len());
    let pattern = [name, "=", "{", "group", "=", "{"];
    if let Some(start) = tokens
        .windows(pattern.len())
        .position(|window| window == pattern)
    {
        scan_fields(
            lua,
            &tokens[start + pattern.len()..],
            &mut left,
            &mut fields,
        );
    }
    fields
        .into_iter()
        .map(|(field, ())| field)
        .chain(left.into_keys())
        .collect()
}

fn literal(lua: &Lua, token: &str) -> Option<String> {
    if !token.starts_with(['"', '\'', '[']) || token.len() == 1 {
        return None;
    }
    lua.load(format!("return {token}"))
        .set_mode(crate::ChunkMode::Text)
        .eval()
        .ok()
}

#[cfg(test)]
#[path = "script_list_tests.rs"]
mod list_tests;

#[cfg(test)]
#[path = "script_curve_tests.rs"]
mod curve_tests;

#[cfg(test)]
#[path = "script_layout_rows_tests.rs"]
mod layout_rows_tests;
#[cfg(test)]
#[path = "script_layout_tests.rs"]
mod layout_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_executed_but_static_fields_keep_source_order() {
        let file = ScriptFile {
            asset_id: "test".into(),
            path: "Assets/example.lua".into(),
            text: r#"
                -- properties = { boolean = false }
                local module = { ["properties"] = {
                    label = [=[Player, }, { trailing]=],
                    offset = {0, math.max(1, 2), 0},
                    ["target"] = "object"; boolean = true,
                } }
                module.properties.b = "asset"
                module.properties.a = 5 + 1
                return module
            "#
            .into(),
        };
        let fields = inspect_script_properties(&file, BTreeMap::new())
            .unwrap()
            .unwrap()
            .fields;
        assert_eq!(
            fields,
            [
                (
                    "label".into(),
                    PropertyValue::Text("Player, }, { trailing".into())
                ),
                ("offset".into(), PropertyValue::Vec3([0.0, 2.0, 0.0])),
                ("target".into(), PropertyValue::ObjectRef(None)),
                ("boolean".into(), PropertyValue::Bool(true)),
                ("a".into(), PropertyValue::Number(6.0)),
                ("b".into(), PropertyValue::AssetRef(None)),
            ]
        );
    }

    fn inspect(properties: &str) -> Result<Vec<(String, PropertyValue)>, String> {
        inspect_all(properties).map(|declared| declared.fields)
    }

    fn inspect_all(properties: &str) -> Result<ScriptProperties, String> {
        let file = ScriptFile {
            asset_id: "list".into(),
            path: "Assets/list.lua".into(),
            text: format!(
                "return {{ properties = {{ {properties} }}, on_start = function() end }}"
            ),
        };
        inspect_script_properties(&file, BTreeMap::new())
            .map(Option::unwrap)
            .map_err(|error| error.message)
    }

    #[test]
    fn a_range_and_a_choice_parse_and_bad_forms_are_refused_with_the_right_form() {
        let declared = inspect_all(
            r#"speed = { 5, min = 0, max = 10 }, mode = { "walk", options = { "walk", "run", "fly" } }, plain = 3"#,
        )
        .unwrap();
        assert_eq!(
            declared.fields,
            [
                ("speed".into(), PropertyValue::Number(5.0)),
                ("mode".into(), PropertyValue::Text("walk".into())),
                ("plain".into(), PropertyValue::Number(3.0)),
            ]
        );
        assert_eq!(
            declared.hint("speed"),
            Some(&PropertyHint::Range {
                min: 0.0,
                max: 10.0
            })
        );
        assert_eq!(
            declared.hint("mode"),
            Some(&PropertyHint::Options(vec![
                "walk".into(),
                "run".into(),
                "fly".into()
            ]))
        );
        assert_eq!(declared.hint("plain"), None);
        // Edges are inside the range.
        assert!(inspect("low = { 0, min = 0, max = 1 }, high = { 1, min = 0, max = 1 }").is_ok());
        let many = (1..=MAX_PROPERTY_OPTIONS)
            .map(|index| format!("\"o{index}\""))
            .collect::<Vec<_>>()
            .join(", ");
        assert!(inspect(&format!("full = {{ \"o1\", options = {{ {many} }} }}")).is_ok());
        let range = "{ 5, min = 0, max = 10 }";
        let choice = r#"{ "walk", options = { "walk", "run" } }"#;
        for (refused, problem, form) in [
            (
                "speed = { 11, min = 0, max = 10 }",
                "default from min to max",
                range,
            ),
            (
                "speed = { -1, min = 0, max = 10 }",
                "default from min to max",
                range,
            ),
            (
                "speed = { 5, min = 10, max = 10 }",
                "min less than max",
                range,
            ),
            (
                "speed = { 5, min = 10, max = 0 }",
                "min less than max",
                range,
            ),
            ("speed = { 5, min = 0 }", "both min and max", range),
            ("speed = { 5, max = 10 }", "both min and max", range),
            (
                "speed = { 5, min = 0, max = 10, step = 1 }",
                "unknown key \"step\"",
                range,
            ),
            ("speed = { 5, min = 0, max = 1/0 }", "finite", range),
            (r#"speed = { "5", min = 0, max = 10 }"#, "numbers", range),
            ("speed = { min = 0, max = 10 }", "one default number", range),
            (
                r#"steps = { "number", 1, 2, min = 0, max = 10 }"#,
                "one default number",
                range,
            ),
            (
                r#"mode = { "swim", options = { "walk", "run" } }"#,
                "among the options",
                choice,
            ),
            (
                r#"mode = { "walk", options = {} }"#,
                "1 to 64 options",
                choice,
            ),
            (
                r#"mode = { "walk", options = { "walk", "walk" } }"#,
                "twice",
                choice,
            ),
            (
                r#"mode = { "walk", options = { "walk", "" } }"#,
                "options of 1 to",
                choice,
            ),
            (
                r#"mode = { "walk", options = { "walk", 2 } }"#,
                "texts",
                choice,
            ),
            (
                r#"mode = { "walk", options = "walk" }"#,
                "list of options",
                choice,
            ),
            (
                r#"mode = { "walk", options = { "walk" }, label = "x" }"#,
                "unknown key \"label\"",
                choice,
            ),
            (
                r#"mode = { "a", "b", options = { "a", "b" } }"#,
                "one default text",
                choice,
            ),
            (r#"mode = { 1, options = { "a" } }"#, "default text", choice),
            (
                r#"both = { 1, min = 0, max = 2, options = { "a" } }"#,
                "either min and max or options",
                choice,
            ),
        ] {
            let error = inspect(refused).unwrap_err();
            assert!(error.contains(problem), "{refused}: {error}");
            assert!(error.contains(form), "{refused}: {error}");
        }
        let over = (0..=MAX_PROPERTY_OPTIONS)
            .map(|index| format!("\"o{index}\""))
            .collect::<Vec<_>>()
            .join(", ");
        assert!(
            inspect(&format!("over = {{ \"o1\", options = {{ {over} }} }}"))
                .unwrap_err()
                .contains("1 to 64 options")
        );
        // Either form inside a list is refused, and the message shows both.
        for refused in [
            "speeds = { { 5, min = 0, max = 10 } }",
            r#"modes = { { "walk", options = { "walk" } } }"#,
        ] {
            let error = inspect(refused).unwrap_err();
            assert!(
                error.contains(range) && error.contains("options = {"),
                "{error}"
            );
        }
    }

    #[test]
    fn a_range_clamps_and_a_stale_choice_falls_back() {
        let range = PropertyHint::Range {
            min: 0.0,
            max: 10.0,
        };
        let choice = PropertyHint::Options(vec!["walk".into(), "run".into()]);
        let number = PropertyValue::Number;
        let text = |text: &str| PropertyValue::Text(text.into());
        let fit = |saved: &PropertyValue, default: &PropertyValue, hint| {
            fitted_property(Some(saved), default, hint).map(|value| value.into_owned())
        };
        assert_eq!(
            fit(&number(12.0), &number(5.0), Some(&range)),
            Some(number(10.0))
        );
        assert_eq!(
            fit(&number(-3.0), &number(5.0), Some(&range)),
            Some(number(0.0))
        );
        assert_eq!(
            fit(&number(7.0), &number(5.0), Some(&range)),
            Some(number(7.0))
        );
        assert_eq!(fit(&number(12.0), &number(5.0), None), Some(number(12.0)));
        assert_eq!(
            fit(&text("run"), &text("walk"), Some(&choice)),
            Some(text("run"))
        );
        assert_eq!(fit(&text("swim"), &text("walk"), Some(&choice)), None);
        assert_eq!(fit(&text("7"), &number(5.0), Some(&range)), None);
        assert!(!range.allows(&number(10.5)) && range.allows(&number(10.0)));
        assert!(!choice.allows(&text("swim")) && choice.allows(&text("run")));
        assert_eq!(range.describe(), "a number from 0 to 10");
        assert_eq!(choice.describe(), r#"one of "walk", "run""#);
    }

    #[test]
    fn a_table_of_strings_declares_a_text_list_and_three_numbers_stay_a_vector() {
        let list = |entries: &[&str]| {
            PropertyValue::TextList(entries.iter().map(|entry| (*entry).to_owned()).collect())
        };
        assert_eq!(
            inspect(r#"lines = { "Hello", "Mind the gap", "object" }, one = { "solo" }, offset = { 1, 2, 3 }"#)
                .unwrap(),
            [
                // Inside a list "object" is only a word.
                ("lines".into(), list(&["Hello", "Mind the gap", "object"])),
                ("one".into(), list(&["solo"])),
                ("offset".into(), PropertyValue::Vec3([1.0, 2.0, 3.0])),
            ]
        );
        for refused in [
            r#"mixed = { "a", 2 }"#,
            r#"keyed = { "a", extra = "b" }"#,
            r#"gap = { [1] = "a", [3] = "c" }"#,
            "empty = {}",
            "four = { 1, 2, 3, 4 }",
            r#"nested = { { "a" } }"#,
        ] {
            let error = inspect(refused).unwrap_err();
            assert!(
                error.contains("three-number vector or list of strings"),
                "{refused}: {error}"
            );
        }
        // One reference word alone is a list of that kind of reference;
        // "sound" is not, and stays a one-entry list of text.
        assert_eq!(
            inspect(r#"stops = { "object" }, models = { "asset" }, spawns = { "prefab" }, rooms = { "scene" }, cue = { "sound" }, pair = { "object", "asset" }"#)
                .unwrap(),
            [
                ("stops".into(), PropertyValue::ObjectList(Vec::new())),
                ("models".into(), PropertyValue::AssetList(Vec::new())),
                ("spawns".into(), PropertyValue::PrefabList(Vec::new())),
                ("rooms".into(), PropertyValue::SceneList(Vec::new())),
                ("cue".into(), list(&["sound"])),
                ("pair".into(), list(&["object", "asset"])),
            ]
        );
        // The word "number" first makes a list of numbers; three bare
        // numbers stay a vector.
        assert_eq!(
            inspect(r#"steps = { "number", 0.5, 2, -3 }, none = { "number" }, three = { "number", 1, 2, 3 }, offset = { 1, 2, 3 }, many = { "two", "number" }"#)
                .unwrap(),
            [
                ("steps".into(), PropertyValue::NumberList(vec![0.5, 2.0, -3.0])),
                ("none".into(), PropertyValue::NumberList(Vec::new())),
                ("three".into(), PropertyValue::NumberList(vec![1.0, 2.0, 3.0])),
                ("offset".into(), PropertyValue::Vec3([1.0, 2.0, 3.0])),
                // Later in a list of text, "number" is only a word.
                ("many".into(), list(&["two", "number"])),
            ]
        );
        for refused in [
            "two = { 1, 2 }",
            r#"gap = { "number", 1, nil, 3 }"#,
            r#"keyed = { "number", 1, x = 2 }"#,
            r#"words = { "number", "two" }"#,
        ] {
            let error = inspect(refused).unwrap_err();
            assert!(
                error.contains("a list of numbers written"),
                "{refused}: {error}"
            );
        }
        assert!(inspect(r#"nan = { "number", 0/0 }"#)
            .unwrap_err()
            .contains("finite"));
        let full = format!("full = {{ \"number\"{} }}", ", 1".repeat(64));
        assert!(inspect(&full).is_ok());
        let over = format!("over = {{ \"number\"{} }}", ", 1".repeat(65));
        assert!(inspect(&over).unwrap_err().contains("64 entries"));
        let long = format!(
            "long = {{ \"{}\" }}",
            "x".repeat(rot_scene::MAX_PROPERTY_TEXT_BYTES + 1)
        );
        assert!(inspect(&long).unwrap_err().contains("entry exceeds"));
    }
}
