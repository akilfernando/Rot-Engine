//! The component properties a Visual Script reads with a Component Property
//! value and changes with Set Component Property. One row per field: the
//! file names the component by its catalog `type` and the field by its
//! catalog name, and the compiler writes Lua from the row. A test in
//! `rot-scene` checks every row against the component catalog.
use super::VariableType;

/// One property a Visual Script can read and set.
#[derive(Debug, PartialEq)]
pub struct ComponentProperty {
    /// The component's `type` in scene files and the component catalog.
    pub component: &'static str,
    /// The component as the Inspector names it.
    pub component_title: &'static str,
    /// The kind Lua's `Object:component(kind)` takes.
    pub lua_kind: &'static str,
    /// The field's name in the component catalog.
    pub field: &'static str,
    /// The field in words, for the editor.
    pub label: &'static str,
    /// The Visual Script type of its value. A colour is an `[r, g, b]` vector.
    pub ty: VariableType,
    /// The Lua property that reads it.
    pub read: &'static str,
    /// The Lua method that sets it.
    pub write: &'static str,
    /// The inclusive range a number, or each channel of a colour, is held to.
    pub range: Option<(f64, f64)>,
}

const fn row(
    component: (&'static str, &'static str, &'static str),
    field: &'static str,
    label: &'static str,
    ty: VariableType,
    (read, write): (&'static str, &'static str),
    range: Option<(f64, f64)>,
) -> ComponentProperty {
    ComponentProperty {
        component: component.0,
        component_title: component.1,
        lua_kind: component.2,
        field,
        label,
        ty,
        read,
        write,
        range,
    }
}

const LIGHT: (&str, &str, &str) = ("light", "Light", "Light");
const MESH_RENDERER: (&str, &str, &str) = ("mesh_renderer", "Mesh Renderer", "MeshRenderer");
const AUDIO_SOURCE: (&str, &str, &str) = ("audio_source", "Audio Source", "AudioSource");
const UI_IMAGE: (&str, &str, &str) = ("ui_image", "Image", "UiImage");
const UI_TEXT: (&str, &str, &str) = ("ui_text", "Text", "UiText");

/// Every property, grouped by component in menu order.
pub const COMPONENT_PROPERTIES: &[ComponentProperty] = &[
    row(
        LIGHT,
        "intensity",
        "Intensity",
        VariableType::Number,
        ("intensity", "set_intensity"),
        Some((0.0, 16.0)),
    ),
    row(
        LIGHT,
        "color",
        "Color",
        VariableType::Vector,
        ("color", "set_color"),
        Some((0.0, 1.0)),
    ),
    row(
        MESH_RENDERER,
        "tint",
        "Tint",
        VariableType::Vector,
        ("tint", "set_tint"),
        Some((0.0, 1.0)),
    ),
    row(
        AUDIO_SOURCE,
        "volume",
        "Volume",
        VariableType::Number,
        ("volume", "set_volume"),
        Some((0.0, 1.0)),
    ),
    row(
        AUDIO_SOURCE,
        "pitch",
        "Pitch",
        VariableType::Number,
        ("pitch", "set_pitch"),
        Some((0.1, 3.0)),
    ),
    row(
        AUDIO_SOURCE,
        "looping",
        "Loop",
        VariableType::Boolean,
        ("looping", "set_looping"),
        None,
    ),
    row(
        UI_IMAGE,
        "fill",
        "Fill",
        VariableType::Number,
        ("fill", "set_fill"),
        Some((0.0, 1.0)),
    ),
    row(
        UI_TEXT,
        "text",
        "Text",
        VariableType::Text,
        ("text", "set_text"),
        None,
    ),
];

/// The row for a component's field.
pub fn component_property(component: &str, field: &str) -> Option<&'static ComponentProperty> {
    COMPONENT_PROPERTIES
        .iter()
        .find(|row| row.component == component && row.field == field)
}

/// The components with properties, once each in table order: `type` and title.
pub fn property_components() -> Vec<(&'static str, &'static str)> {
    let mut components: Vec<(&'static str, &'static str)> = Vec::new();
    for row in COMPONENT_PROPERTIES {
        if !components.iter().any(|(known, _)| *known == row.component) {
            components.push((row.component, row.component_title));
        }
    }
    components
}

/// The properties of one component, in table order.
pub fn properties_of(component: &str) -> impl Iterator<Item = &'static ComponentProperty> + '_ {
    COMPONENT_PROPERTIES
        .iter()
        .filter(move |row| row.component == component)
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
         number is held to the range below, so a set never fails; Text takes any value as text, \
         as `log` does. A colour is an `[r, g, b]` vector; setting a Mesh Renderer's tint keeps \
         its alpha. When the target has no such component, a read gives 0, false, empty text or \
         `[0, 0, 0]`, a set does nothing, and the Console shows one warning per script and \
         component, such as \
         `On Update › Set Component Property (events[0].actions[0]): Crate has no Light component`.\n\n\
         | `component` | `field` | Type | Range | Lua |\n| --- | --- | --- | --- | --- |\n",
    );
    for row in COMPONENT_PROPERTIES {
        let ty = match row.ty {
            VariableType::Number => "number",
            VariableType::Boolean => "Boolean",
            VariableType::Text => "text",
            _ => "[r, g, b] vector",
        };
        let range = row
            .range
            .map_or_else(|| "—".to_owned(), |(low, high)| format!("{low}..{high}"));
        let _ = writeln!(
            out,
            "| `{}` ({}) | `{}` ({}) | {ty} | {range} | `{}.{}`, `:{}(value)` |",
            row.component,
            row.component_title,
            row.field,
            row.label,
            row.lua_kind,
            row.read,
            row.write
        );
    }
}
