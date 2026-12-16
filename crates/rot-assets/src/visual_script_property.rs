//! The component properties a Visual Script reads with a Component Property
//! value and changes with Set Component Property: the fields of
//! [`crate::runtime_fields::RUNTIME_FIELDS`]. The file names the component by
//! its catalog `type` and the field by its catalog name, and the compiler
//! writes Lua from the entry.
use super::VariableType;
use crate::runtime_fields::{RuntimeField, Setter, ValueKind, RUNTIME_FIELDS};

impl RuntimeField {
    /// The Visual Script type of the field's value. A colour is an
    /// `[r, g, b]` vector and a whole number a number.
    pub fn ty(&self) -> VariableType {
        match self.kind {
            ValueKind::Number | ValueKind::Whole => VariableType::Number,
            ValueKind::Toggle => VariableType::Boolean,
            ValueKind::Color => VariableType::Vector,
            ValueKind::Text => VariableType::Text,
        }
    }
}

/// Lua that finds a component on an object, warning once per script and
/// component when the object has none, and the helpers that read, hold to a
/// range and set through it. Emitted only in scripts that use them, after
/// `warn_once`.
pub(super) const LUA_HELPERS: &str = "\
local function component_on(host, object, kind, place)
    if not object then
        return nil
    end
    local found = object:component(kind)
    if not found then
        warn_once(host, \"component \" .. kind, place .. \": \" .. tostring(object.name) .. \" has no \" .. kind .. \" component\")
    end
    return found
end
local function property(host, object, kind, key, fallback, place)
    local found = component_on(host, object, kind, place)
    local value = found and found[key]
    if value == nil then
        return fallback
    end
    if type(value) == \"table\" then
        return { value[1], value[2], value[3] }
    end
    return value
end
local function hold(value, low, high)
    if value ~= value then
        return low
    end
    return math.min(math.max(value, low), high)
end
local function set_property(host, object, kind, method, value, place)
    local found = component_on(host, object, kind, place)
    if found then
        found[method](found, value)
    end
end
";

/// Lua that sets a component property Lua assigns, such as an Animator's
/// `enabled`. Emitted after [`LUA_HELPERS`] only in scripts that use it.
pub(super) const ASSIGN_HELPER: &str = "\
local function set_field(host, object, kind, key, value, place)
    local found = component_on(host, object, kind, place)
    if found then
        found[key] = value
    end
end
";

/// Lua that rounds a number to a whole one within 32 bits, 0 for NaN.
/// Emitted only in scripts that set a whole-number property.
pub(super) const WHOLE_HELPER: &str = "\
local function whole(value)
    if value ~= value then
        return 0
    end
    return math.floor(math.min(math.max(value, -2147483648), 2147483647) + 0.5)
end
";

/// The reference rows for the generated document.
pub(super) fn reference(out: &mut String) {
    use std::fmt::Write as _;
    out.push_str(
        "\n## Component properties\n\n\
         A value can be `{ \"component\": type, \"field\": name, \"target\": ... }`: a property of \
         a component on the target (`target` is optional; the script's own object by default, \
         and the same choices as an action's `target`). `set_component_property` changes one. \
         Only these are available; any other component or field is refused with the path to it. \
         A read gives the value at the start of the tick, and a set shows on the next tick. A \
         number is held to the range below, so a set never fails, and a whole number is rounded; \
         saving a script refuses a number written in the file outside the range. Text takes any \
         value as text, as `log` does. A colour is an `[r, g, b]` vector; setting a colour keeps \
         its alpha. When the target has no such component, a read gives 0, false, empty text or \
         `[0, 0, 0]`, a set does nothing, and the Console shows one warning per script and \
         component, such as \
         `On Update › Set Component Property (events[0].actions[0]): Crate has no Light component`. \
         A Sprite Renderer's frame past its last, a Slider's value outside its own range and an \
         Input Field's text past its length follow the Lua setter's rules.\n\n\
         | `component` | `field` | Type | Range | Lua |\n| --- | --- | --- | --- | --- |\n",
    );
    for row in RUNTIME_FIELDS {
        let ty = match row.kind {
            ValueKind::Number => "number",
            ValueKind::Whole => "whole number",
            ValueKind::Toggle => "Boolean",
            ValueKind::Text => "text",
            ValueKind::Color => "[r, g, b] vector",
        };
        let range = row
            .range
            .map_or_else(|| "—".to_owned(), |(low, high)| format!("{low}..{high}"));
        let set = match row.write {
            Setter::Method(method) => format!(":{method}(value)"),
            Setter::Assign => format!(".{} = value", row.read),
        };
        let _ = writeln!(
            out,
            "| `{}` ({}) | `{}` ({}) | {ty} | {range} | `{}.{}`, `{set}` |",
            row.component, row.component_title, row.field, row.label, row.lua_kind, row.read,
        );
    }
}

/// Refuse a Set Component Property whose value, written in the file as a
/// number or a vector of numbers, is outside its field's range. Run when a
/// script is saved; a file that loads with one still compiles and holds the
/// value to the range.
pub(super) fn check_ranges(script: &super::VisualScript) -> super::Result<()> {
    fn walk(nodes: &[super::Node], path: &str) -> super::Result<()> {
        for (index, node) in nodes.iter().enumerate() {
            let path = format!("{path}[{index}]");
            if node.spec.name == "set_component_property" {
                let row = node.name("component").zip(node.name("field")).and_then(
                    |(component, field)| crate::runtime_fields::runtime_field(component, field),
                );
                if let (Some(row), Some(super::Arg::Value(value))) = (row, node.arg("value")) {
                    check(row, value, &format!("{path}.value"))?;
                }
            }
            for (field, arg) in node.spec.fields.iter().zip(&node.args) {
                if let Some(super::Arg::Actions(actions)) = arg {
                    walk(actions, &format!("{path}.{}", field.key))?;
                }
            }
        }
        Ok(())
    }
    fn check(row: &RuntimeField, value: &super::Expr, path: &str) -> super::Result<()> {
        let Some((low, high)) = row.range else {
            return Ok(());
        };
        let numbers: Vec<f64> = match value {
            super::Expr::Number(number) => vec![*number],
            super::Expr::Vector(channels) => channels
                .iter()
                .filter_map(|channel| match channel {
                    super::Expr::Number(number) => Some(*number),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        };
        match numbers
            .iter()
            .find(|number| !(low..=high).contains(*number))
        {
            Some(outside) => Err(super::at(
                path,
                format!(
                    "{} {} takes {low}..{high}; {outside} is outside it",
                    row.component_title, row.label
                ),
            )),
            None => Ok(()),
        }
    }
    walk(&script.events, "events")?;
    for (index, function) in script.functions.iter().enumerate() {
        walk(&function.actions, &format!("functions[{index}].actions"))?;
    }
    Ok(())
}

/// One row per component with its fields as the editor lists them.
pub(super) fn guide_fields() -> String {
    use std::fmt::Write as _;
    let mut out = String::from("| Component | Properties |\n| --- | --- |\n");
    for (component, title) in crate::runtime_fields::field_components() {
        let fields: Vec<String> = crate::runtime_fields::fields_of(component)
            .map(|row| match (row.kind, row.range) {
                (_, Some((low, high))) => format!("{} ({low}..{high})", row.label),
                (ValueKind::Whole, None) => format!("{} (whole number)", row.label),
                _ => row.label.to_owned(),
            })
            .collect();
        let _ = writeln!(out, "| {title} | {} |", fields.join(", "));
    }
    out
}
