//! Visual Script: a `.vscript` JSON file of events and the actions each runs.
//! It is a Script asset whose text is the Lua that [`compile`] produces, so
//! Play, Build, hot reload and the Inspector treat it exactly like a `.lua`.
use crate::{error, AssetError, MAX_LUA_SOURCE_BYTES};
use serde_json::{Map, Value};
use std::fmt::Write as _;

pub const EXTENSION: &str = ".vscript";
const MAX_DEPTH: usize = 32;
const MAX_NAME_BYTES: usize = 128;
const HEADER: &str = "-- Generated from a .vscript file. Edit the .vscript file.\n";

pub fn is_visual_script(source: &str) -> bool {
    source.ends_with(EXTENSION)
}

/// The script text of a Script asset's file bytes: the file itself for Lua,
/// the compiled Lua for a Visual Script. Every comparison of catalog text
/// with file bytes goes through here.
pub fn script_text(source: &str, bytes: &[u8]) -> Result<String> {
    let visual = is_visual_script(source);
    let text = std::str::from_utf8(bytes).map_err(|_| {
        error(if visual {
            "Visual Script source must be UTF-8"
        } else {
            "Lua source must be UTF-8"
        })
    })?;
    if visual {
        compile(text)
    } else {
        Ok(text.to_owned())
    }
}

/// One key of an event or action.
pub struct Field {
    pub key: &'static str,
    pub required: bool,
    pub about: &'static str,
}

/// One event (`on`) or action (`do`). The compiler accepts exactly these keys,
/// and the reference served to AI apps is generated from the same table.
pub struct Spec {
    pub name: &'static str,
    pub about: &'static str,
    pub fields: &'static [Field],
    pub example: &'static str,
}

const fn req(key: &'static str, about: &'static str) -> Field {
    Field {
        key,
        required: true,
        about,
    }
}
const fn opt(key: &'static str, about: &'static str) -> Field {
    Field {
        key,
        required: false,
        about,
    }
}
const ACTIONS_FIELD: Field = req("actions", "List of actions to run in order.");
const TARGET: Field = opt(
    "target",
    "`\"self\"` (default), `\"other\"` in trigger and collision events, or the name of an object variable.",
);

pub const EVENTS: &[Spec] = &[
    Spec {
        name: "start",
        about: "Once, when Play starts or the object is spawned.",
        fields: &[ACTIONS_FIELD],
        example: r#"{ "on": "start", "actions": [{ "do": "log", "message": "Hello" }] }"#,
    },
    Spec {
        name: "update",
        about: "Every simulation tick.",
        fields: &[ACTIONS_FIELD],
        example: r#"{ "on": "update", "actions": [{ "do": "rotate", "by": [0, 90, 0] }] }"#,
    },
    Spec {
        name: "enable",
        about: "When the object becomes active.",
        fields: &[ACTIONS_FIELD],
        example: r#"{ "on": "enable", "actions": [{ "do": "log", "message": "On" }] }"#,
    },
    Spec {
        name: "disable",
        about: "When the object stops being active.",
        fields: &[ACTIONS_FIELD],
        example: r#"{ "on": "disable", "actions": [{ "do": "log", "message": "Off" }] }"#,
    },
    Spec {
        name: "trigger_enter",
        about: "When another collider enters this sensor. `other` is that object.",
        fields: &[ACTIONS_FIELD],
        example: r#"{ "on": "trigger_enter", "actions": [{ "do": "destroy", "target": "other" }] }"#,
    },
    Spec {
        name: "trigger_exit",
        about: "When another collider leaves this sensor.",
        fields: &[ACTIONS_FIELD],
        example: r#"{ "on": "trigger_exit", "actions": [{ "do": "log", "message": "Left" }] }"#,
    },
    Spec {
        name: "collision_enter",
        about: "When solid contact with `other` begins.",
        fields: &[ACTIONS_FIELD],
        example: r#"{ "on": "collision_enter", "actions": [{ "do": "play_sound", "sound": "hit" }] }"#,
    },
    Spec {
        name: "click",
        about: "When a player activates the Canvas Button this script is on.",
        fields: &[ACTIONS_FIELD],
        example: r#"{ "on": "click", "actions": [{ "do": "load_scene", "scene": "Level 1" }] }"#,
    },
    Spec {
        name: "value_changed",
        about: "When a player changes this Canvas Slider or Input Field.",
        fields: &[ACTIONS_FIELD],
        example: r#"{ "on": "value_changed", "actions": [{ "do": "log", "message": "Changed" }] }"#,
    },
    Spec {
        name: "animation_event",
        about: "When Animator or Timeline playback on this object crosses the named event.",
        fields: &[req("name", "Event marker name."), ACTIONS_FIELD],
        example: r#"{ "on": "animation_event", "name": "step", "actions": [{ "do": "play_sound", "sound": "hit" }] }"#,
    },
    Spec {
        name: "event",
        about: "When any script emits the named event (`emit`, or `host.emit` in Lua).",
        fields: &[req("name", "Event name."), ACTIONS_FIELD],
        example: r#"{ "on": "event", "name": "open", "actions": [{ "do": "set_enabled", "value": false }] }"#,
    },
];

pub const ACTIONS: &[Spec] = &[
    Spec {
        name: "move",
        about: "Adds a vector to the target's position, relative to its parent.",
        fields: &[
            req("by", "Vector in units."),
            opt("per_second", "Multiply by the tick length. Default `true`."),
            TARGET,
        ],
        example: r#"{ "do": "move", "by": [0, 0, 2], "per_second": true, "target": "self" }"#,
    },
    Spec {
        name: "rotate",
        about: "Adds degrees to the target's X, Y and Z rotation.",
        fields: &[
            req("by", "Vector in degrees."),
            opt("per_second", "Multiply by the tick length. Default `true`."),
            TARGET,
        ],
        example: r#"{ "do": "rotate", "by": [0, 90, 0], "per_second": true, "target": "self" }"#,
    },
    Spec {
        name: "set_position",
        about: "Sets the target's position, relative to its parent.",
        fields: &[req("value", "Vector."), TARGET],
        example: r#"{ "do": "set_position", "value": [0, 1, 0], "target": "self" }"#,
    },
    Spec {
        name: "set_scale",
        about: "Sets the target's scale.",
        fields: &[req("value", "Vector."), TARGET],
        example: r#"{ "do": "set_scale", "value": [2, 2, 2], "target": "self" }"#,
    },
    Spec {
        name: "set_enabled",
        about: "Turns the target object on or off.",
        fields: &[req("value", "Boolean."), TARGET],
        example: r#"{ "do": "set_enabled", "value": false, "target": "door" }"#,
    },
    Spec {
        name: "destroy",
        about: "Removes the target and its children for this Play session.",
        fields: &[TARGET],
        example: r#"{ "do": "destroy", "target": "other" }"#,
    },
    Spec {
        name: "spawn",
        about: "Creates an instance of a prefab variable.",
        fields: &[
            req("prefab", "Name of a prefab variable."),
            opt("position", "Vector. Default: the target's world position."),
            TARGET,
        ],
        example: r#"{ "do": "spawn", "prefab": "coin", "position": [0, 1, 0], "target": "self" }"#,
    },
    Spec {
        name: "play_sound",
        about: "Plays the sound assigned to a sound variable.",
        fields: &[req("sound", "Name of a sound variable.")],
        example: r#"{ "do": "play_sound", "sound": "hit" }"#,
    },
    Spec {
        name: "load_scene",
        about: "Loads a scene from Scenes in Build after this tick.",
        fields: &[req("scene", "Scene name or file.")],
        example: r#"{ "do": "load_scene", "scene": "Level 1" }"#,
    },
    Spec {
        name: "log",
        about: "Writes a line to the Console.",
        fields: &[req("message", "Any value.")],
        example: r#"{ "do": "log", "message": { "var": "count" } }"#,
    },
    Spec {
        name: "wait",
        about: "Pauses this event's remaining actions. Other events keep running.",
        fields: &[req("seconds", "Number of scaled seconds.")],
        example: r#"{ "do": "wait", "seconds": 2 }"#,
    },
    Spec {
        name: "set",
        about: "Sets a variable for this object.",
        fields: &[
            req("var", "Variable name."),
            req("value", "Value of the variable's type."),
        ],
        example: r#"{ "do": "set", "var": "count", "value": 0 }"#,
    },
    Spec {
        name: "add",
        about: "Adds to a number or vector variable for this object.",
        fields: &[
            req("var", "Variable name."),
            req("value", "Number or vector."),
        ],
        example: r#"{ "do": "add", "var": "count", "value": 1 }"#,
    },
    Spec {
        name: "emit",
        about: "Sends a named event to every script listening for it.",
        fields: &[req("event", "Event name."), opt("payload", "Any value.")],
        example: r#"{ "do": "emit", "event": "open", "payload": 1 }"#,
    },
    Spec {
        name: "if",
        about: "Runs `then` when the condition holds, otherwise `else`.",
        fields: &[
            req("condition", "A condition."),
            req("then", "Actions."),
            opt("else", "Actions."),
        ],
        example: r#"{ "do": "if", "condition": { "left": { "var": "count" }, "op": ">=", "right": 3 }, "then": [{ "do": "log", "message": "Three" }], "else": [] }"#,
    },
];

/// The variables the table examples use, so every example compiles.
#[cfg(test)]
const EXAMPLE_VARIABLES: &str = r#"[{ "name": "count", "value": 0 }, { "name": "door", "type": "object" },
    { "name": "coin", "type": "prefab" }, { "name": "hit", "type": "sound" }]"#;

/// Markdown reference for `rot_tools` `topic:visual_script`.
pub fn reference_markdown() -> String {
    let mut out = String::from(
        "# Visual Script format\n\n\
         A `.vscript` file under Assets is a Script: attach it with a Script component \
         (`source_kind: \"asset\"`) like a `.lua` file. It is JSON:\n\n\
         ```json\n{\n  \"variables\": [{ \"name\": \"speed\", \"value\": 90 }, { \"name\": \"door\", \"type\": \"object\" }],\n  \
         \"events\": [{ \"on\": \"update\", \"actions\": [{ \"do\": \"rotate\", \"by\": [0, { \"var\": \"speed\" }, 0] }] }]\n}\n```\n\n\
         Unknown keys are refused with the path to the key, and the asset is Invalid until fixed.\n\n\
         ## Variables\n\n\
         `{ \"name\", \"value\" }` declares a number, Boolean, text or `[x, y, z]` variable with a default. \
         `{ \"name\", \"type\" }` with `object`, `sound` or `prefab` declares an empty reference. \
         Names are letters, digits and `_`. Variables appear in the Script Inspector, where each object can \
         override them. `set` and `add` change this object's copy during Play.\n\n\
         ## Values and conditions\n\n\
         A value is a JSON number, Boolean, string or `[x, y, z]` (each item a number value); \
         `{ \"var\": name }`; or `{ \"get\": \"dt\" | \"time\" | \"axis\" | \"button\", \"name\" }` \
         (`axis` and `button` need an Input action `name`; `button` is true while held). \
         A condition is `{ \"left\", \"op\": \"==\" | \"!=\" | \"<\" | \"<=\" | \">\" | \">=\", \"right\" }` \
         or a Boolean value.\n\n\
         ## Events\n\nEach event is `{ \"on\", \"actions\": [...] }`. An event with a `wait` runs its actions \
         as a coroutine.\n\n",
    );
    let table = |out: &mut String, specs: &[Spec], key: &str| {
        out.push_str("| Name | Runs / does | Keys | Example |\n| --- | --- | --- | --- |\n");
        for spec in specs {
            let keys = spec
                .fields
                .iter()
                .map(|field| {
                    let flag = if field.required { "" } else { " (optional)" };
                    format!("`{}`{flag}: {}", field.key, field.about)
                })
                .collect::<Vec<_>>()
                .join("<br>");
            let _ = writeln!(
                out,
                "| `{key}: {}` | {} | {} | `{}` |",
                spec.name,
                spec.about,
                keys.replace('|', "\\|"),
                spec.example
            );
        }
    };
    table(&mut out, EVENTS, "on");
    out.push_str("\n## Actions\n\nEach action is `{ \"do\", ... }`.\n\n");
    table(&mut out, ACTIONS, "do");
    out.push_str(
        "\nThe generated Lua starts with a `-- Generated from` comment and marks each action with \
         `-- events[E].actions[N]`, so a Console error line can be traced back to the file.\n",
    );
    out
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ty {
    Number,
    Bool,
    Text,
    Vector,
    Object,
    Sound,
    Prefab,
}
impl Ty {
    fn name(self) -> &'static str {
        match self {
            Ty::Number => "a number",
            Ty::Bool => "a Boolean",
            Ty::Text => "text",
            Ty::Vector => "an [x, y, z] vector",
            Ty::Object => "an object",
            Ty::Sound => "a sound",
            Ty::Prefab => "a prefab",
        }
    }
}

#[derive(Clone, Copy)]
struct Scope {
    other: bool,
    indent: usize,
}

struct Compiler {
    vars: Vec<(String, Ty)>,
}

type Result<T> = std::result::Result<T, AssetError>;

fn at(path: &str, message: impl std::fmt::Display) -> AssetError {
    error(format!("{path}: {message}"))
}

fn object<'a>(path: &str, value: &'a Value) -> Result<&'a Map<String, Value>> {
    value
        .as_object()
        .ok_or_else(|| at(path, "expected an object { ... }"))
}

fn array<'a>(path: &str, value: &'a Value) -> Result<&'a Vec<Value>> {
    value
        .as_array()
        .ok_or_else(|| at(path, "expected a list [ ... ]"))
}

fn known_keys(path: &str, map: &Map<String, Value>, allowed: &[&str]) -> Result<()> {
    for key in map.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(at(
                &format!("{path}.{key}"),
                format!("unknown key; expected one of {}", allowed.join(", ")),
            ));
        }
    }
    Ok(())
}

fn name<'a>(path: &str, value: Option<&'a Value>) -> Result<&'a str> {
    let text = value
        .and_then(Value::as_str)
        .ok_or_else(|| at(path, "expected a name in quotes"))?;
    if text.is_empty() || text.len() > MAX_NAME_BYTES {
        return Err(at(path, format!("names are 1 to {MAX_NAME_BYTES} bytes")));
    }
    Ok(text)
}

fn lua_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            ch if (ch as u32) < 0x20 || ch == '\u{7f}' => {
                let _ = write!(out, "\\{:03}", ch as u32);
            }
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

fn number(value: f64) -> String {
    if value < 0.0 {
        format!("({value:?})")
    } else {
        format!("{value:?}")
    }
}

const KEYWORDS: &[&str] = &[
    "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "global", "goto",
    "if", "in", "local", "nil", "not", "or", "repeat", "return", "then", "true", "until", "while",
];

fn variable_name(path: &str, value: Option<&Value>) -> Result<String> {
    let text = value
        .and_then(Value::as_str)
        .ok_or_else(|| at(path, "expected a variable name in quotes"))?;
    let mut bytes = text.bytes();
    let valid = bytes
        .next()
        .is_some_and(|first| first == b'_' || first.is_ascii_alphabetic())
        && bytes.all(|byte| byte == b'_' || byte.is_ascii_alphanumeric())
        && text.len() <= 64
        && !KEYWORDS.contains(&text);
    if !valid {
        return Err(at(
            path,
            format!("{text:?} is not a valid name; use up to 64 letters, digits and _, not starting with a digit"),
        ));
    }
    Ok(text.to_owned())
}

/// Compile a Visual Script to Lua. Pure and deterministic: the same input
/// always produces the same bytes.
pub fn compile(json: &str) -> Result<String> {
    let root: Value = serde_json::from_str(json)
        .map_err(|failure| error(format!("not valid JSON: {failure}")))?;
    let root = object("file", &root)?;
    known_keys("file", root, &["variables", "events"])?;
    let mut compiler = Compiler { vars: Vec::new() };
    let mut properties = String::new();
    let mut state = String::new();
    if let Some(variables) = root.get("variables") {
        for (index, variable) in array("variables", variables)?.iter().enumerate() {
            let path = format!("variables[{index}]");
            let map = object(&path, variable)?;
            known_keys(&path, map, &["name", "value", "type"])?;
            let name = variable_name(&format!("{path}.name"), map.get("name"))?;
            if compiler.vars.iter().any(|(known, _)| *known == name) {
                return Err(at(
                    &format!("{path}.name"),
                    format!("{name:?} is declared twice"),
                ));
            }
            let (default, ty) = match (map.get("value"), map.get("type")) {
                (Some(value), None) => compiler.default(&format!("{path}.value"), value)?,
                (None, Some(kind)) => match kind.as_str() {
                    Some("object") => ("\"object\"".into(), Ty::Object),
                    Some("sound") => ("\"sound\"".into(), Ty::Sound),
                    Some("prefab") => ("\"prefab\"".into(), Ty::Prefab),
                    _ => {
                        return Err(at(
                            &format!("{path}.type"),
                            "expected \"object\", \"sound\" or \"prefab\"",
                        ))
                    }
                },
                _ => return Err(at(&path, "needs either \"value\" or \"type\"")),
            };
            let _ = writeln!(properties, "        {name} = {default},");
            let copy = if ty == Ty::Vector {
                format!("{{ properties.{name}[1], properties.{name}[2], properties.{name}[3] }}")
            } else {
                format!("properties.{name}")
            };
            let _ = writeln!(state, "        vars.{name} = {copy}");
            compiler.vars.push((name, ty));
        }
    }
    let events = root
        .get("events")
        .ok_or_else(|| at("file", "needs an \"events\" list"))?;
    // One Lua callback per event kind, in a fixed order.
    const CALLBACKS: &[(&str, &str, &str)] = &[
        ("start", "on_start", "transform, properties, host"),
        ("enable", "on_enable", "transform, properties, host"),
        ("disable", "on_disable", "transform, properties, host"),
        ("update", "on_update", "transform, properties, dt, host"),
        (
            "trigger_enter",
            "on_trigger_enter",
            "transform, properties, other, host",
        ),
        (
            "trigger_exit",
            "on_trigger_exit",
            "transform, properties, other, host",
        ),
        (
            "collision_enter",
            "on_collision_enter",
            "transform, properties, other, host, contact",
        ),
        ("click", "on_click", "transform, properties, host"),
        (
            "value_changed",
            "on_value_changed",
            "transform, properties, host",
        ),
        (
            "animation_event",
            "on_animation_event",
            "transform, properties, event_name, host",
        ),
    ];
    let mut bodies: Vec<String> = vec![String::new(); CALLBACKS.len()];
    let events = array("events", events)?;
    // Listeners register first in on_start, so a start action can emit to them.
    let mut listeners = String::new();
    for (index, event) in events.iter().enumerate() {
        let path = format!("events[{index}]");
        let map = object(&path, event)?;
        let on = map
            .get("on")
            .and_then(Value::as_str)
            .ok_or_else(|| at(&format!("{path}.on"), "expected an event name in quotes"))?;
        let spec = EVENTS.iter().find(|spec| spec.name == on).ok_or_else(|| {
            at(
                &format!("{path}.on"),
                format!(
                    "unknown event {on:?}; expected one of {}",
                    EVENTS
                        .iter()
                        .map(|spec| spec.name)
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            )
        })?;
        compiler.check_fields(&path, map, "on", spec)?;
        let actions = array(&format!("{path}.actions"), &map["actions"])?;
        let waits = compiler.waits(actions);
        let mut body = String::new();
        let _ = writeln!(body, "        -- {path}: on {on}");
        let (target, indent, scope) = match on {
            "event" => {
                let event = name(&format!("{path}.name"), map.get("name"))?;
                let _ = writeln!(
                    body,
                    "        host.on({}, function(payload, host)",
                    lua_string(event)
                );
                (
                    &mut listeners,
                    3,
                    Scope {
                        other: false,
                        indent: 3,
                    },
                )
            }
            _ => {
                let slot = CALLBACKS
                    .iter()
                    .position(|(event, _, _)| *event == on)
                    .expect("every event but `event` has a callback");
                let other = matches!(on, "trigger_enter" | "trigger_exit" | "collision_enter");
                if on == "animation_event" {
                    let marker = name(&format!("{path}.name"), map.get("name"))?;
                    let _ = writeln!(body, "        if event_name == {} then", lua_string(marker));
                    (&mut bodies[slot], 3, Scope { other, indent: 3 })
                } else {
                    (&mut bodies[slot], 2, Scope { other, indent: 2 })
                }
            }
        };
        let mut scope = scope;
        if waits {
            let _ = writeln!(body, "{}host.start_coroutine(function()", pad(indent));
            scope.indent = indent + 1;
        }
        for (number, action) in actions.iter().enumerate() {
            let action_path = format!("{path}.actions[{number}]");
            let _ = writeln!(body, "{}-- {action_path}", pad(scope.indent));
            compiler.action(&mut body, &action_path, action, scope, 0)?;
        }
        if waits {
            let _ = writeln!(body, "{}end)", pad(indent));
        }
        if indent == 3 {
            let _ = writeln!(body, "        end{}", if on == "event" { ")" } else { "" });
        }
        target.push_str(&body);
    }
    let mut out = String::from(HEADER);
    out.push_str(
        "local vars\n\
         local function wrap(angle)\n    return (angle + 3.141592653589793) % 6.283185307179586 - 3.141592653589793\n\
         end\n\
         -- Poses staged this tick, so several moves of one object add up.\n\
         local staged = {}\n\
         local function pose(object, host)\n    local entry = staged[object.id]\n    \
         if entry and entry.frame == host.frame() then\n        return entry.pose\n    end\n    \
         return object.transform\nend\n\
         local function place(object, host, pose)\n    object:set_transform(pose)\n    \
         staged[object.id] = { frame = host.frame(), pose = pose }\nend\n\
         local function number_text(n)\n    if n % 1 == 0 and n > -1e15 and n < 1e15 then\n        \
         return string.format(\"%d\", n)\n    end\n    return tostring(n)\nend\n\
         local function text(value)\n    if type(value) == \"number\" then\n        return number_text(value)\n    end\n    \
         if type(value) == \"table\" and value[3] ~= nil then\n        \
         return number_text(value[1]) .. \", \" .. number_text(value[2]) .. \", \" .. number_text(value[3])\n    end\n    \
         return tostring(value)\nend\n\
         local function state(properties)\n    if vars == nil then\n        vars = {}\n",
    );
    out.push_str(&state);
    out.push_str("    end\n    return vars\nend\n\nreturn {\n    properties = {\n");
    out.push_str(&properties);
    out.push_str("    },\n");
    let start = CALLBACKS
        .iter()
        .position(|(event, _, _)| *event == "start")
        .expect("start callback");
    if !listeners.is_empty() || bodies.iter().all(String::is_empty) {
        bodies[start] = listeners + &bodies[start];
    }
    for ((_, callback, parameters), body) in CALLBACKS.iter().zip(&bodies) {
        if body.is_empty() && !(*callback == "on_start" && bodies.iter().all(String::is_empty)) {
            continue;
        }
        let _ = writeln!(out, "    {callback} = function({parameters})");
        out.push_str("        local v = state(properties)\n");
        out.push_str(body);
        out.push_str("    end,\n");
    }
    out.push_str("}\n");
    if out.len() > MAX_LUA_SOURCE_BYTES {
        return Err(error(format!(
            "the generated Lua is over {MAX_LUA_SOURCE_BYTES} bytes (MAX_LUA_SOURCE_BYTES)"
        )));
    }
    Ok(out)
}

fn pad(indent: usize) -> String {
    "    ".repeat(indent)
}

impl Compiler {
    fn var(&self, path: &str, value: Option<&Value>) -> Result<(String, Ty)> {
        let name = value
            .and_then(Value::as_str)
            .ok_or_else(|| at(path, "expected a variable name in quotes"))?;
        self.vars
            .iter()
            .find(|(known, _)| known == name)
            .map(|(known, ty)| (known.clone(), *ty))
            .ok_or_else(|| {
                at(
                    path,
                    format!("no variable named {name:?}; declare it in variables"),
                )
            })
    }

    fn default(&self, path: &str, value: &Value) -> Result<(String, Ty)> {
        match value {
            Value::String(text)
                if matches!(text.as_str(), "object" | "asset" | "prefab" | "sound") =>
            {
                Err(at(
                    path,
                    format!("the text {text:?} is reserved; declare a reference with \"type\""),
                ))
            }
            Value::Number(_) | Value::Bool(_) | Value::String(_) => self.value(path, value, 0),
            Value::Array(items) if items.len() == 3 && items.iter().all(Value::is_number) => {
                self.value(path, value, 0)
            }
            _ => Err(at(
                path,
                "a default is a number, Boolean, text or three numbers",
            )),
        }
    }

    fn value(&self, path: &str, value: &Value, depth: usize) -> Result<(String, Ty)> {
        if depth > MAX_DEPTH {
            return Err(at(path, "nested too deeply"));
        }
        Ok(match value {
            Value::Number(number_value) => (
                number(
                    number_value
                        .as_f64()
                        .ok_or_else(|| at(path, "number out of range"))?,
                ),
                Ty::Number,
            ),
            Value::Bool(flag) => (flag.to_string(), Ty::Bool),
            Value::String(text) => (lua_string(text), Ty::Text),
            Value::Array(items) => {
                if items.len() != 3 {
                    return Err(at(path, "a vector is [x, y, z]"));
                }
                let mut parts = Vec::with_capacity(3);
                for (index, item) in items.iter().enumerate() {
                    parts.push(self.expect(
                        &format!("{path}[{index}]"),
                        item,
                        Ty::Number,
                        depth + 1,
                    )?);
                }
                (format!("{{ {} }}", parts.join(", ")), Ty::Vector)
            }
            Value::Object(map) if map.contains_key("var") => {
                known_keys(path, map, &["var"])?;
                let (name, ty) = self.var(&format!("{path}.var"), map.get("var"))?;
                (format!("v.{name}"), ty)
            }
            Value::Object(map) if map.contains_key("get") => {
                known_keys(path, map, &["get", "name"])?;
                let get = map["get"].as_str().unwrap_or_default();
                match get {
                    "dt" | "time" => {
                        known_keys(path, map, &["get"])?;
                        (format!("host.{get}()"), Ty::Number)
                    }
                    "axis" => {
                        let action = name(&format!("{path}.name"), map.get("name"))?;
                        (format!("host.axis({})", lua_string(action)), Ty::Number)
                    }
                    "button" => {
                        let action = name(&format!("{path}.name"), map.get("name"))?;
                        (
                            format!("host.button({}).held", lua_string(action)),
                            Ty::Bool,
                        )
                    }
                    _ => {
                        return Err(at(
                            &format!("{path}.get"),
                            "expected \"dt\", \"time\", \"axis\" or \"button\"",
                        ))
                    }
                }
            }
            Value::Object(_) => return Err(at(path, "a value object needs \"var\" or \"get\"")),
            Value::Null => return Err(at(path, "null is not a value")),
        })
    }

    fn expect(&self, path: &str, value: &Value, ty: Ty, depth: usize) -> Result<String> {
        let (code, found) = self.value(path, value, depth)?;
        if found != ty {
            return Err(at(
                path,
                format!("expected {}, found {}", ty.name(), found.name()),
            ));
        }
        Ok(code)
    }

    fn condition(&self, path: &str, value: &Value) -> Result<String> {
        let Some(map) = value.as_object().filter(|map| map.contains_key("op")) else {
            return self.expect(path, value, Ty::Bool, 0);
        };
        known_keys(path, map, &["left", "op", "right"])?;
        let side = |key: &str| {
            map.get(key)
                .ok_or_else(|| at(path, format!("needs \"{key}\"")))
                .and_then(|value| self.value(&format!("{path}.{key}"), value, 0))
        };
        let (left, left_ty) = side("left")?;
        let (right, right_ty) = side("right")?;
        let op = match map["op"].as_str() {
            Some(op @ ("==" | "<" | "<=" | ">" | ">=")) => op,
            Some("!=") => "~=",
            _ => return Err(at(&format!("{path}.op"), "expected ==, !=, <, <=, > or >=")),
        };
        if left_ty != right_ty {
            return Err(at(
                path,
                format!("compares {} with {}", left_ty.name(), right_ty.name()),
            ));
        }
        if left_ty == Ty::Vector || (!matches!(op, "==" | "~=") && left_ty != Ty::Number) {
            return Err(at(
                &format!("{path}.op"),
                format!("cannot compare {} with {op}", left_ty.name()),
            ));
        }
        Ok(format!("({left} {op} {right})"))
    }

    fn check_fields(
        &self,
        path: &str,
        map: &Map<String, Value>,
        head: &str,
        spec: &Spec,
    ) -> Result<()> {
        let mut allowed = vec![head];
        allowed.extend(spec.fields.iter().map(|field| field.key));
        known_keys(path, map, &allowed)?;
        for field in spec.fields.iter().filter(|field| field.required) {
            if !map.contains_key(field.key) {
                return Err(at(
                    path,
                    format!("{head} {:?} needs \"{}\"", spec.name, field.key),
                ));
            }
        }
        Ok(())
    }

    fn waits(&self, actions: &[Value]) -> bool {
        actions
            .iter()
            .any(|action| match action.get("do").and_then(Value::as_str) {
                Some("wait") => true,
                Some("if") => ["then", "else"].iter().any(|branch| {
                    action
                        .get(*branch)
                        .and_then(Value::as_array)
                        .is_some_and(|actions| self.waits(actions))
                }),
                _ => false,
            })
    }

    fn target(&self, path: &str, map: &Map<String, Value>, scope: Scope) -> Result<Option<String>> {
        Ok(match map.get("target") {
            None => None,
            Some(Value::String(text)) if text == "self" => None,
            Some(Value::String(text)) if text == "other" => {
                if !scope.other {
                    return Err(at(
                        &format!("{path}.target"),
                        "\"other\" exists only in trigger and collision events",
                    ));
                }
                Some("other".into())
            }
            Some(value) => {
                let (name, ty) = self.var(&format!("{path}.target"), Some(value))?;
                if ty != Ty::Object {
                    return Err(at(
                        &format!("{path}.target"),
                        format!("{name:?} is {}, not an object variable", ty.name()),
                    ));
                }
                Some(format!("v.{name}"))
            }
        })
    }

    fn action(
        &self,
        out: &mut String,
        path: &str,
        action: &Value,
        scope: Scope,
        depth: usize,
    ) -> Result<()> {
        if depth > MAX_DEPTH {
            return Err(at(path, "nested too deeply"));
        }
        let map = object(path, action)?;
        let what = map
            .get("do")
            .and_then(Value::as_str)
            .ok_or_else(|| at(&format!("{path}.do"), "expected an action name in quotes"))?;
        let spec = ACTIONS
            .iter()
            .find(|spec| spec.name == what)
            .ok_or_else(|| {
                at(
                    &format!("{path}.do"),
                    format!(
                        "unknown action {what:?}; expected one of {}",
                        ACTIONS
                            .iter()
                            .map(|spec| spec.name)
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                )
            })?;
        self.check_fields(path, map, "do", spec)?;
        let i = pad(scope.indent);
        let field = |key: &str| format!("{path}.{key}");
        let target = self.target(path, map, scope)?;
        let handle = target.clone().unwrap_or_else(|| "host.self".into());
        match what {
            "move" | "rotate" | "set_position" | "set_scale" => {
                let key = if matches!(what, "move" | "rotate") {
                    "by"
                } else {
                    "value"
                };
                let vector = self.expect(&field(key), &map[key], Ty::Vector, depth)?;
                let per_second = match map.get("per_second") {
                    None => true,
                    Some(Value::Bool(flag)) => *flag,
                    Some(_) => return Err(at(&field("per_second"), "expected true or false")),
                };
                let _ = writeln!(out, "{i}do");
                let _ = writeln!(out, "{i}    local d = {vector}");
                let _ = writeln!(out, "{i}    local o = {handle}");
                let _ = writeln!(out, "{i}    local t = o and pose(o, host)");
                let _ = writeln!(out, "{i}    if t then");
                let pose = "t";
                let j = format!("{i}        ");
                let part = match what {
                    "move" | "set_position" => "translation",
                    "rotate" => "rotation",
                    _ => "scale",
                };
                let step = if per_second { " * host.dt()" } else { "" };
                for axis in 1..=3 {
                    let _ = match what {
                        "move" => writeln!(out, "{j}{pose}.{part}[{axis}] = {pose}.{part}[{axis}] + d[{axis}]{step}"),
                        "rotate" => writeln!(
                            out,
                            "{j}{pose}.{part}[{axis}] = wrap({pose}.{part}[{axis}] + d[{axis}] * 0.017453292519943295{step})"
                        ),
                        _ => writeln!(out, "{j}{pose}.{part}[{axis}] = d[{axis}]"),
                    };
                }
                let _ = writeln!(out, "{i}        place(o, host, t)");
                let _ = writeln!(out, "{i}    end");
                let _ = writeln!(out, "{i}end");
            }
            "set_enabled" => {
                let value = self.expect(&field("value"), &map["value"], Ty::Bool, depth)?;
                let _ = writeln!(out, "{i}do");
                let _ = writeln!(out, "{i}    local o = {handle}");
                let _ = writeln!(out, "{i}    if o then o:set_enabled({value}) end");
                let _ = writeln!(out, "{i}end");
            }
            "destroy" => {
                let _ = writeln!(out, "{i}do");
                let _ = writeln!(out, "{i}    local o = {handle}");
                let _ = writeln!(out, "{i}    if o then host.destroy(o) end");
                let _ = writeln!(out, "{i}end");
            }
            "spawn" => {
                let (prefab, ty) = self.var(&field("prefab"), map.get("prefab"))?;
                if ty != Ty::Prefab {
                    return Err(at(
                        &field("prefab"),
                        format!("{prefab:?} is not a prefab variable"),
                    ));
                }
                let _ = writeln!(out, "{i}do");
                let _ = writeln!(out, "{i}    local o = {handle}");
                let _ = writeln!(out, "{i}    if v.{prefab} and o then");
                let _ = writeln!(out, "{i}        local pose = o.world_transform");
                if let Some(position) = map.get("position") {
                    let position = self.expect(&field("position"), position, Ty::Vector, depth)?;
                    let _ = writeln!(out, "{i}        local p = {position}");
                    let _ = writeln!(out, "{i}        pose.translation = {{ p[1], p[2], p[3] }}");
                }
                let _ = writeln!(out, "{i}        host.spawn(v.{prefab}, pose)");
                let _ = writeln!(out, "{i}    end");
                let _ = writeln!(out, "{i}end");
            }
            "play_sound" => {
                let (sound, ty) = self.var(&field("sound"), map.get("sound"))?;
                if ty != Ty::Sound {
                    return Err(at(
                        &field("sound"),
                        format!("{sound:?} is not a sound variable"),
                    ));
                }
                let _ = writeln!(
                    out,
                    "{i}if v.{sound} then host.play_sound({}) end",
                    lua_string(&sound)
                );
            }
            "load_scene" => {
                let scene = self.expect(&field("scene"), &map["scene"], Ty::Text, depth)?;
                let _ = writeln!(out, "{i}host.load_scene({scene})");
            }
            "log" => {
                let (message, _) = self.value(&field("message"), &map["message"], depth)?;
                let _ = writeln!(out, "{i}host.log(text({message}))");
            }
            "wait" => {
                let seconds = self.expect(&field("seconds"), &map["seconds"], Ty::Number, depth)?;
                let _ = writeln!(out, "{i}host.wait({seconds})");
            }
            "set" | "add" => {
                let (name, ty) = self.var(&field("var"), map.get("var"))?;
                if what == "add" && !matches!(ty, Ty::Number | Ty::Vector) {
                    return Err(at(
                        &field("var"),
                        format!("{name:?} is {}; add needs a number or vector", ty.name()),
                    ));
                }
                let value = self.expect(&field("value"), &map["value"], ty, depth)?;
                match (what, ty) {
                    ("set", Ty::Vector) => {
                        let _ = writeln!(out, "{i}do");
                        let _ = writeln!(out, "{i}    local d = {value}");
                        let _ = writeln!(out, "{i}    v.{name} = {{ d[1], d[2], d[3] }}");
                        let _ = writeln!(out, "{i}end");
                    }
                    ("set", _) => {
                        let _ = writeln!(out, "{i}v.{name} = {value}");
                    }
                    (_, Ty::Vector) => {
                        let _ = writeln!(out, "{i}do");
                        let _ = writeln!(out, "{i}    local d = {value}");
                        let _ = writeln!(
                            out,
                            "{i}    v.{name} = {{ v.{name}[1] + d[1], v.{name}[2] + d[2], v.{name}[3] + d[3] }}"
                        );
                        let _ = writeln!(out, "{i}end");
                    }
                    _ => {
                        let _ = writeln!(out, "{i}v.{name} = v.{name} + {value}");
                    }
                }
            }
            "emit" => {
                let event = name(&field("event"), map.get("event"))?;
                match map.get("payload") {
                    Some(payload) => {
                        let (payload, _) = self.value(&field("payload"), payload, depth)?;
                        let _ = writeln!(out, "{i}host.emit({}, {payload})", lua_string(event));
                    }
                    None => {
                        let _ = writeln!(out, "{i}host.emit({})", lua_string(event));
                    }
                }
            }
            "if" => {
                let condition = self.condition(&field("condition"), &map["condition"])?;
                let _ = writeln!(out, "{i}if {condition} then");
                let inner = Scope {
                    indent: scope.indent + 1,
                    ..scope
                };
                for (index, action) in array(&field("then"), &map["then"])?.iter().enumerate() {
                    self.action(
                        out,
                        &format!("{path}.then[{index}]"),
                        action,
                        inner,
                        depth + 1,
                    )?;
                }
                if let Some(otherwise) = map.get("else") {
                    let otherwise = array(&field("else"), otherwise)?;
                    if !otherwise.is_empty() {
                        let _ = writeln!(out, "{i}else");
                        for (index, action) in otherwise.iter().enumerate() {
                            self.action(
                                out,
                                &format!("{path}.else[{index}]"),
                                action,
                                inner,
                                depth + 1,
                            )?;
                        }
                    }
                }
                let _ = writeln!(out, "{i}end");
            }
            _ => unreachable!("every action in ACTIONS is compiled"),
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "visual_script_tests.rs"]
mod tests;
