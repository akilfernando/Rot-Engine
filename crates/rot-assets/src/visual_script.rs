//! Visual Script: a `.vscript` JSON file of events and the actions each runs.
//! It is a Script asset whose text is the Lua that [`compile`] produces, so
//! Play, Build, hot reload and the Inspector treat it exactly like a `.lua`.
//!
//! [`VisualScript::parse`] reads the file into a typed model, checking its
//! shape from the [`FieldKind`] of each key; [`VisualScript::compile`] checks
//! names and types and writes the Lua; [`VisualScript::to_json`] writes the
//! file back. The editor edits the model.
use crate::{error, AssetError, MAX_LUA_SOURCE_BYTES};
use serde_json::{Map, Value};
use std::fmt::Write as _;

#[path = "visual_script_calc.rs"]
mod calc;
pub use calc::{sentence, Calc, CalcOp, Shape, MAX_CALC_DEPTH};
#[path = "visual_script_call.rs"]
mod call;
#[path = "visual_script_lines.rs"]
mod lines;
#[path = "visual_script_property.rs"]
mod property;
pub use crate::runtime_fields::{
    field_components, fields_of, runtime_field, RuntimeField, Setter, ValueKind, WriteLands,
    RUNTIME_FIELDS,
};
pub use call::{CALL_RESULTS, MAX_CALL_ARGS};
pub use lines::{ActionLine, ActionLines};
use lines::{Marks, Part};

pub const EXTENSION: &str = ".vscript";
/// A Target spelling that cannot be a declared variable name.
pub const CURRENT_OBJECT_TARGET: &str = "$current";
const MAX_DEPTH: usize = 32;
/// The component and field a new Component Property starts with.
const DEFAULT_PROPERTY: (&str, &str) = ("light", "intensity");
/// Repeat and While run at most this many times in all, per event each
/// time it runs and per tick; a Wait starts the count again.
pub const MAX_LOOP_STEPS: usize = 10_000;
/// At most this many Repeat and While actions inside one another.
pub const MAX_LOOP_DEPTH: usize = 8;
/// At most this many functions in one file.
pub const MAX_FUNCTIONS: usize = 32;
/// At most this many inputs on one function.
pub const MAX_INPUTS: usize = 8;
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

/// The type of a variable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VariableType {
    Number,
    Boolean,
    Text,
    Vector,
    Object,
    Sound,
    Prefab,
}

impl VariableType {
    pub const ALL: &'static [Self] = &[
        Self::Number,
        Self::Boolean,
        Self::Text,
        Self::Vector,
        Self::Object,
        Self::Sound,
        Self::Prefab,
    ];

    /// What a new variable of this type starts as.
    pub fn default_value(self) -> VariableValue {
        match self {
            Self::Number => VariableValue::Number(0.0),
            Self::Boolean => VariableValue::Bool(false),
            Self::Text => VariableValue::Text(String::new()),
            Self::Vector => VariableValue::Vector([0.0; 3]),
            Self::Object => VariableValue::Object,
            Self::Sound => VariableValue::Sound,
            Self::Prefab => VariableValue::Prefab,
        }
    }

    /// The types a function's input can have.
    pub const INPUTS: &'static [Self] = &[Self::Number, Self::Boolean, Self::Text, Self::Vector];

    /// The type's name in the file: `number`, `boolean`, `text`, `vector`,
    /// `object`, `sound` or `prefab`.
    pub fn file_name(self) -> &'static str {
        match self {
            Self::Number => "number",
            Self::Boolean => "boolean",
            Self::Text => "text",
            Self::Vector => "vector",
            Self::Object => "object",
            Self::Sound => "sound",
            Self::Prefab => "prefab",
        }
    }

    /// A value of this type, for a key that takes this variable's value.
    pub fn default_expr(self) -> Option<Expr> {
        Some(match self {
            Self::Number => Expr::Number(0.0),
            Self::Boolean => Expr::Bool(false),
            Self::Text => Expr::Text(String::new()),
            Self::Vector => Expr::vector([0.0; 3]),
            Self::Object | Self::Sound | Self::Prefab => return None,
        })
    }
}

/// What a key holds. The parser checks a file's shape from it and the editor
/// draws one control per kind, so a new action needs no editor code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    /// A value of `[x, y, z]` type.
    Vector,
    Number,
    /// A Boolean value.
    Bool,
    /// A text value.
    Text,
    /// A value of any type.
    Value,
    /// `"self"`, `"other"`, `"$current"` or the name of an object variable.
    Target,
    /// The name of a variable of one of these types.
    Variable(&'static [VariableType]),
    /// The name of one of the project's Game Variables.
    GameVariable,
    /// A component's `type` from [`RUNTIME_FIELDS`].
    Component,
    /// A field of the component the node's `component` key names.
    Property,
    /// A fixed name, such as an event name.
    Name,
    Condition,
    Actions,
    /// The name of one of the file's functions.
    Function,
    /// One value per input of the function the node's `function` key
    /// names: `[{ "name", "value" }]`.
    Inputs,
    /// The name of a function a Lua script on the target offers.
    ScriptFunction,
    /// A list of values of any type, at most [`MAX_CALL_ARGS`].
    Values,
}

impl FieldKind {
    /// What a new required key of this kind starts as.
    pub fn default_arg(self) -> Arg {
        match self {
            Self::Vector => Arg::Value(Expr::vector([0.0; 3])),
            Self::Number => Arg::Value(Expr::Number(1.0)),
            Self::Bool => Arg::Value(Expr::Bool(true)),
            Self::Text | Self::Value => Arg::Value(Expr::Text(String::new())),
            Self::Target => Arg::Name("self".into()),
            Self::Variable(_)
            | Self::GameVariable
            | Self::Name
            | Self::Function
            | Self::ScriptFunction => Arg::Name(String::new()),
            Self::Inputs => Arg::Inputs(Vec::new()),
            Self::Values => Arg::Values(Vec::new()),
            Self::Component => Arg::Name(DEFAULT_PROPERTY.0.into()),
            Self::Property => Arg::Name(DEFAULT_PROPERTY.1.into()),
            Self::Condition => Arg::Condition(Condition::Compare {
                left: Expr::Number(0.0),
                op: Op::Eq,
                right: Expr::Number(0.0),
            }),
            Self::Actions => Arg::Actions(Vec::new()),
        }
    }
}

/// One key of an event or action.
#[derive(Debug, PartialEq)]
pub struct Field {
    pub key: &'static str,
    /// The key in words, for the editor.
    pub label: &'static str,
    pub kind: FieldKind,
    pub required: bool,
    pub about: &'static str,
}

/// One event (`on`) or action (`do`). The compiler accepts exactly these keys,
/// and the reference served to AI apps is generated from the same table.
#[derive(Debug, PartialEq)]
pub struct Spec {
    pub name: &'static str,
    /// The name in words, for the editor.
    pub title: &'static str,
    pub about: &'static str,
    pub fields: &'static [Field],
    pub example: &'static str,
}

const fn req(
    key: &'static str,
    label: &'static str,
    kind: FieldKind,
    about: &'static str,
) -> Field {
    Field {
        key,
        label,
        kind,
        required: true,
        about,
    }
}
const fn opt(
    key: &'static str,
    label: &'static str,
    kind: FieldKind,
    about: &'static str,
) -> Field {
    Field {
        key,
        label,
        kind,
        required: false,
        about,
    }
}
const ACTIONS_FIELD: Field = req(
    "actions",
    "Actions",
    FieldKind::Actions,
    "List of actions to run in order.",
);
const TARGET: Field = opt(
    "target",
    "Target",
    FieldKind::Target,
    "`\"self\"` (default), `\"other\"` in trigger and collision events, `\"$current\"` in a tag loop, or an object variable.",
);
const PER_SECOND: Field = opt(
    "per_second",
    "Per Second",
    FieldKind::Bool,
    "Multiply by the tick length. Default `true`.",
);

pub const EVENTS: &[Spec] = &[
    Spec {
        name: "start",
        title: "Start",
        about: "Once, when Play starts or the object is spawned.",
        fields: &[ACTIONS_FIELD],
        example: r#"{ "on": "start", "actions": [{ "do": "log", "message": "Hello" }] }"#,
    },
    Spec {
        name: "update",
        title: "Update",
        about: "Every simulation tick.",
        fields: &[ACTIONS_FIELD],
        example: r#"{ "on": "update", "actions": [{ "do": "rotate", "by": [0, 90, 0] }] }"#,
    },
    Spec {
        name: "enable",
        title: "Enable",
        about: "When the object becomes active.",
        fields: &[ACTIONS_FIELD],
        example: r#"{ "on": "enable", "actions": [{ "do": "log", "message": "On" }] }"#,
    },
    Spec {
        name: "disable",
        title: "Disable",
        about: "When the object stops being active.",
        fields: &[ACTIONS_FIELD],
        example: r#"{ "on": "disable", "actions": [{ "do": "log", "message": "Off" }] }"#,
    },
    Spec {
        name: "trigger_enter",
        title: "Trigger Enter",
        about: "When another collider enters this sensor. `other` is that object.",
        fields: &[ACTIONS_FIELD],
        example: r#"{ "on": "trigger_enter", "actions": [{ "do": "destroy", "target": "other" }] }"#,
    },
    Spec {
        name: "trigger_exit",
        title: "Trigger Exit",
        about: "When another collider leaves this sensor.",
        fields: &[ACTIONS_FIELD],
        example: r#"{ "on": "trigger_exit", "actions": [{ "do": "log", "message": "Left" }] }"#,
    },
    Spec {
        name: "collision_enter",
        title: "Collision Enter",
        about: "When solid contact with `other` begins.",
        fields: &[ACTIONS_FIELD],
        example: r#"{ "on": "collision_enter", "actions": [{ "do": "play_sound", "sound": "hit" }] }"#,
    },
    Spec {
        name: "click",
        title: "Click",
        about: "When a player activates the Canvas Button this script is on.",
        fields: &[ACTIONS_FIELD],
        example: r#"{ "on": "click", "actions": [{ "do": "load_scene", "scene": "Level 1" }] }"#,
    },
    Spec {
        name: "value_changed",
        title: "Value Changed",
        about: "When a player changes this Canvas Slider or Input Field.",
        fields: &[ACTIONS_FIELD],
        example: r#"{ "on": "value_changed", "actions": [{ "do": "log", "message": "Changed" }] }"#,
    },
    Spec {
        name: "animation_event",
        title: "Animation Event",
        about: "When Animator or Timeline playback on this object crosses the named event.",
        fields: &[
            req("name", "Name", FieldKind::Name, "Event marker name."),
            ACTIONS_FIELD,
        ],
        example: r#"{ "on": "animation_event", "name": "step", "actions": [{ "do": "play_sound", "sound": "hit" }] }"#,
    },
    Spec {
        name: "event",
        title: "Event",
        about: "When any script emits the named event (`emit`, or `host.emit` in Lua).",
        fields: &[
            req("name", "Name", FieldKind::Name, "Event name."),
            ACTIONS_FIELD,
        ],
        example: r#"{ "on": "event", "name": "open", "actions": [{ "do": "set_enabled", "value": false }] }"#,
    },
    Spec {
        name: "button_pressed",
        title: "Button Pressed",
        about: "Once, on the tick an Input action's button goes down. Keyboard, mouse and gamepad alike.",
        fields: &[INPUT_ACTION, ACTIONS_FIELD],
        example: r#"{ "on": "button_pressed", "action": "jump", "actions": [{ "do": "add", "var": "count", "value": 1 }] }"#,
    },
    Spec {
        name: "button_released",
        title: "Button Released",
        about: "Once, on the tick an Input action's button goes up.",
        fields: &[INPUT_ACTION, ACTIONS_FIELD],
        example: r#"{ "on": "button_released", "action": "jump", "actions": [{ "do": "log", "message": "Up" }] }"#,
    },
    Spec {
        name: "button_triggered",
        title: "Button Triggered",
        about: "Once, on the tick an Input action's Hold, Tap or Double Tap completes; at the press for a plain button.",
        fields: &[INPUT_ACTION, ACTIONS_FIELD],
        example: r#"{ "on": "button_triggered", "action": "charge", "actions": [{ "do": "log", "message": "Charged" }] }"#,
    },
    Spec {
        name: "game_variable_changed",
        title: "Game Variable Changed",
        about: "Once, on the tick after any script changed the Game Variable's value.",
        fields: &[GAME_VARIABLE, ACTIONS_FIELD],
        example: r#"{ "on": "game_variable_changed", "game": "presses", "actions": [{ "do": "log", "message": { "game": "presses", "type": "number" } }] }"#,
    },
];

const INPUT_ACTION: Field = req(
    "action",
    "Input Action",
    FieldKind::Name,
    "Name of a button Input action, as in Project Settings › Input Actions.",
);

const GAME_VARIABLE: Field = req(
    "game",
    "Game Variable",
    FieldKind::GameVariable,
    "Name of a Game Variable, as in Project Settings › Game Variables.",
);

pub const ACTIONS: &[Spec] = &[
    Spec {
        name: "move",
        title: "Move",
        about: "Adds a vector to the target's position, relative to its parent.",
        fields: &[
            req("by", "By", FieldKind::Vector, "Vector in units."),
            PER_SECOND,
            TARGET,
        ],
        example: r#"{ "do": "move", "by": [0, 0, 2], "per_second": true, "target": "self" }"#,
    },
    Spec {
        name: "rotate",
        title: "Rotate",
        about: "Adds degrees to the target's X, Y and Z rotation.",
        fields: &[
            req("by", "By", FieldKind::Vector, "Vector in degrees."),
            PER_SECOND,
            TARGET,
        ],
        example: r#"{ "do": "rotate", "by": [0, 90, 0], "per_second": true, "target": "self" }"#,
    },
    Spec {
        name: "set_position",
        title: "Set Position",
        about: "Sets the target's position, relative to its parent.",
        fields: &[req("value", "Value", FieldKind::Vector, "Vector."), TARGET],
        example: r#"{ "do": "set_position", "value": [0, 1, 0], "target": "self" }"#,
    },
    Spec {
        name: "set_scale",
        title: "Set Scale",
        about: "Sets the target's scale.",
        fields: &[req("value", "Value", FieldKind::Vector, "Vector."), TARGET],
        example: r#"{ "do": "set_scale", "value": [2, 2, 2], "target": "self" }"#,
    },
    Spec {
        name: "set_enabled",
        title: "Set Enabled",
        about: "Turns the target object on or off.",
        fields: &[req("value", "Value", FieldKind::Bool, "Boolean."), TARGET],
        example: r#"{ "do": "set_enabled", "value": false, "target": "door" }"#,
    },
    Spec {
        name: "destroy",
        title: "Destroy",
        about: "Removes the target and its children for this Play session.",
        fields: &[TARGET],
        example: r#"{ "do": "destroy", "target": "other" }"#,
    },
    Spec {
        name: "spawn",
        title: "Spawn",
        about: "Creates an instance of a prefab variable.",
        fields: &[
            req(
                "prefab",
                "Prefab",
                FieldKind::Variable(&[VariableType::Prefab]),
                "Name of a prefab variable.",
            ),
            opt(
                "position",
                "Position",
                FieldKind::Vector,
                "Vector. Default: the target's world position.",
            ),
            TARGET,
        ],
        example: r#"{ "do": "spawn", "prefab": "coin", "position": [0, 1, 0], "target": "self" }"#,
    },
    Spec {
        name: "play_sound",
        title: "Play Sound",
        about: "Plays the sound assigned to a sound variable.",
        fields: &[req(
            "sound",
            "Sound",
            FieldKind::Variable(&[VariableType::Sound]),
            "Name of a sound variable.",
        )],
        example: r#"{ "do": "play_sound", "sound": "hit" }"#,
    },
    Spec {
        name: "load_scene",
        title: "Load Scene",
        about: "Loads a scene from Scenes in Build after this tick.",
        fields: &[req(
            "scene",
            "Scene",
            FieldKind::Text,
            "Scene name or file.",
        )],
        example: r#"{ "do": "load_scene", "scene": "Level 1" }"#,
    },
    Spec {
        name: "log",
        title: "Log",
        about: "Writes a line to the Console.",
        fields: &[req("message", "Message", FieldKind::Value, "Any value.")],
        example: r#"{ "do": "log", "message": { "var": "count" } }"#,
    },
    Spec {
        name: "wait",
        title: "Wait",
        about: "Pauses this event's remaining actions. Other events keep running.",
        fields: &[req(
            "seconds",
            "Seconds",
            FieldKind::Number,
            "Number of scaled seconds.",
        )],
        example: r#"{ "do": "wait", "seconds": 2 }"#,
    },
    Spec {
        name: "set",
        title: "Set Variable",
        about: "Sets a variable for this object.",
        fields: &[
            req(
                "var",
                "Variable",
                FieldKind::Variable(VariableType::ALL),
                "Variable name.",
            ),
            req(
                "value",
                "Value",
                FieldKind::Value,
                "Value of the variable's type.",
            ),
        ],
        example: r#"{ "do": "set", "var": "count", "value": 0 }"#,
    },
    Spec {
        name: "add",
        title: "Add to Variable",
        about: "Adds to a number or vector variable for this object.",
        fields: &[
            req(
                "var",
                "Variable",
                FieldKind::Variable(&[VariableType::Number, VariableType::Vector]),
                "Variable name.",
            ),
            req("value", "Value", FieldKind::Value, "Number or vector."),
        ],
        example: r#"{ "do": "add", "var": "count", "value": 1 }"#,
    },
    Spec {
        name: "set_game_variable",
        title: "Set Game Variable",
        about: "Sets a Game Variable, shared by every script and kept across scene loads.",
        fields: &[
            GAME_VARIABLE,
            req(
                "value",
                "Value",
                FieldKind::Value,
                "Number, Boolean or text of the Game Variable's type.",
            ),
        ],
        example: r#"{ "do": "set_game_variable", "game": "door_open", "value": true }"#,
    },
    Spec {
        name: "add_game_variable",
        title: "Add to Game Variable",
        about: "Adds to a number Game Variable.",
        fields: &[
            GAME_VARIABLE,
            req("value", "Value", FieldKind::Number, "Number."),
        ],
        example: r#"{ "do": "add_game_variable", "game": "presses", "value": 1 }"#,
    },
    Spec {
        name: "set_component_property",
        title: "Set Component Property",
        about: "Sets a property of a component on the target, such as a Light's intensity.",
        fields: &[
            req(
                "component",
                "Component",
                FieldKind::Component,
                "Component type from the Component properties list, such as `\"light\"`.",
            ),
            req(
                "field",
                "Property",
                FieldKind::Property,
                "Field of that component, such as `\"intensity\"`.",
            ),
            req(
                "value",
                "Value",
                FieldKind::Value,
                "Value of the property's type; held to its range. Text takes any value.",
            ),
            TARGET,
        ],
        example: r#"{ "do": "set_component_property", "component": "light", "field": "intensity", "value": 2, "target": "self" }"#,
    },
    Spec {
        name: "emit",
        title: "Emit Event",
        about: "Sends a named event to every script listening for it.",
        fields: &[
            req("event", "Event", FieldKind::Name, "Event name."),
            opt("payload", "Payload", FieldKind::Value, "Any value."),
        ],
        example: r#"{ "do": "emit", "event": "open", "payload": 1 }"#,
    },
    Spec {
        name: "if",
        title: "If",
        about: "Runs `then` when the condition holds, otherwise `else`.",
        fields: &[
            req(
                "condition",
                "Condition",
                FieldKind::Condition,
                "A condition.",
            ),
            req("then", "Then", FieldKind::Actions, "Actions."),
            opt("else", "Else", FieldKind::Actions, "Actions."),
        ],
        example: r#"{ "do": "if", "condition": { "left": { "var": "count" }, "op": ">=", "right": 3 }, "then": [{ "do": "log", "message": "Three" }], "else": [] }"#,
    },
    Spec {
        name: "for_each_tagged",
        title: "For Each Tagged Object",
        about: "Runs the actions once for each object with the tag, in scene order.",
        fields: &[
            req("tag", "Tag", FieldKind::Text, "Text value matched exactly."),
            req(
                "actions",
                "Actions",
                FieldKind::Actions,
                "Actions for each match.",
            ),
        ],
        example: r#"{ "do": "for_each_tagged", "tag": "gate", "actions": [{ "do": "move", "target": "$current", "by": [0, 2, 0], "per_second": false }] }"#,
    },
    Spec {
        name: "repeat",
        title: "Repeat",
        about: "Runs the actions a number of times. Index counts from 1.",
        fields: &[
            req(
                "times",
                "Times",
                FieldKind::Number,
                "Number of times. A fraction is rounded down; 0 or less runs nothing.",
            ),
            req(
                "actions",
                "Actions",
                FieldKind::Actions,
                "Actions to repeat.",
            ),
        ],
        example: r#"{ "do": "repeat", "times": 3, "actions": [{ "do": "log", "message": { "get": "index" } }] }"#,
    },
    Spec {
        name: "while",
        title: "While",
        about: "Runs the actions again and again while the condition holds.",
        fields: &[
            req(
                "condition",
                "Condition",
                FieldKind::Condition,
                "Checked before each run.",
            ),
            req(
                "actions",
                "Actions",
                FieldKind::Actions,
                "Actions to repeat.",
            ),
        ],
        example: r#"{ "do": "while", "condition": { "left": { "var": "count" }, "op": "<", "right": 3 }, "actions": [{ "do": "add", "var": "count", "value": 1 }] }"#,
    },
    Spec {
        name: "run_function",
        title: "Run Function",
        about: "Runs one of this file's functions, then goes on when it ends.",
        fields: &[
            req(
                "function",
                "Function",
                FieldKind::Function,
                "Name of a function in `functions`.",
            ),
            opt(
                "inputs",
                "Inputs",
                FieldKind::Inputs,
                "One `{ \"name\", \"value\" }` per input of the function, each value of the input's type.",
            ),
        ],
        example: r#"{ "do": "run_function", "function": "show_presses", "inputs": [{ "name": "count", "value": 3 }] }"#,
    },
    call::SPEC,
];

/// The Calculations section of the reference: one row and example per operation.
fn calc_reference(out: &mut String) {
    out.push_str(
        "\n## Calculations\n\n\
         A value can be `{ \"calc\": operation, \"args\": [ ... ] }`: an operation on number or \
         vector values, which can be calculations too, at most 8 inside one another. Each \
         operand must be the type the operation takes there; a mismatch is refused with the \
         path to the operand, such as `events[0].actions[0].value.args[1]: Scale takes a number \
         here, found an [x, y, z] vector`. The editor reads a calculation out, such as \
         `speed × 2 + 1`.\n\n\
         When a result is not a finite number (division or remainder by zero, an overflow, \
         normalizing a zero vector) it is 0, or `[0, 0, 0]` for a vector, and the Console shows \
         one warning for that place, such as \
         `On Update › Set Variable (events[0].actions[0].value): division by zero; using 0`. \
         `random` uses the game's seeded random numbers, so a replay gives the same values.\n\n\
         | Operation | Takes | Gives | Result | Example |\n| --- | --- | --- | --- | --- |\n",
    );
    for op in CalcOp::ALL {
        let shapes = |list: &[Shape]| {
            list.iter()
                .map(|shape| match shape {
                    Shape::Number => "number",
                    Shape::Vector => "vector",
                })
                .collect::<Vec<_>>()
                .join(", ")
        };
        let (takes, gives) = op.operands(Shape::Number);
        let mut takes = shapes(takes);
        let gives = shapes(&[gives]);
        if matches!(op, CalcOp::Add | CalcOp::Subtract) {
            takes.push_str(" (or vector, vector, giving a vector)");
        }
        let _ = writeln!(
            out,
            "| `{}` | {takes} | {gives} | {} | `{}` |",
            op.name(),
            op.about(),
            calc_example(op)
        );
    }
}

/// An example of each operation, using the `speed` and `aim` variables.
fn calc_example(op: CalcOp) -> String {
    let (takes, _) = op.operands(Shape::Number);
    let args = takes
        .iter()
        .enumerate()
        .map(|(index, shape)| match (shape, index) {
            (Shape::Number, 0) => "{ \"var\": \"speed\" }".to_owned(),
            (Shape::Number, index) => (index + 1).to_string(),
            (Shape::Vector, 0) => "{ \"var\": \"aim\" }".to_owned(),
            (Shape::Vector, _) => "[0, 1, 0]".to_owned(),
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!("{{ \"calc\": \"{}\", \"args\": [{args}] }}", op.name())
}

/// The variables the table examples use, so every example compiles.
#[cfg(test)]
const EXAMPLE_VARIABLES: &str = r#"[{ "name": "count", "value": 0 }, { "name": "door", "type": "object" },
    { "name": "coin", "type": "prefab" }, { "name": "hit", "type": "sound" }]"#;

/// The creator guide's table of the fields Set Component Property reaches,
/// one row per component, from [`RUNTIME_FIELDS`].
pub fn guide_fields_markdown() -> String {
    property::guide_fields()
}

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
         ## Functions\n\n\
         `functions`, between `variables` and `events`, lists actions to run from several places:\n\n\
         ```json\n\"functions\": [{ \"name\": \"show_presses\", \"inputs\": [{ \"name\": \"count\", \"type\": \"number\" }],\n  \
         \"actions\": [{ \"do\": \"log\", \"message\": { \"input\": \"count\" } }] }]\n```\n\n\
         `run_function` runs one and the event goes on when it ends. Each input is `{ \"name\", \"type\" }` \
         with `number`, `boolean`, `text` or `vector`; a call gives every input a value of its type, and \
         `{ \"input\": name }` reads it inside that function only. Each run has its own inputs. Names follow \
         the variable name rule. A file has at most 32 functions, each with at most 8 inputs. A function \
         cannot run itself, directly or through another function. There are no return values: a function \
         changes variables. A function that waits makes the event that runs it a coroutine. Loop steps \
         count towards the limit of the event that runs the function; in a file with functions, only the \
         first loop to reach the limit warns. Warnings name the place as `Function show_presses › ...`. \
         An editor from before functions refuses a file that has them.\n\n\
         ## Game Variables\n\n\
         Game Variables belong to the project (Project Settings › Game Variables, or \
         `project_game_variables_set`), not to one script: every Visual Script and Lua script \
         (`host.vars`) reads and sets the same values. Each has a name, a type (`number`, \
         `boolean` or `text`) and a default. They keep their values across scene loads and \
         return to their defaults when Play starts. Read one with \
         `{ \"game\": name, \"type\": \"number\" | \"boolean\" | \"text\" }` wherever a value \
         goes; set it with `set_game_variable` or `add_game_variable`; react with the \
         `game_variable_changed` event. The file does not hold the project's list, so the \
         name and type are checked when the script runs: an unknown name or a different \
         type stops the script with an error naming the variable.\n\n\
         ## Values and conditions\n\n\
         A value is a JSON number, Boolean, string or `[x, y, z]` (each item a number value); \
         `{ \"var\": name }`; `{ \"game\": name, \"type\" }`; \
         or `{ \"get\": \"dt\" | \"time\" | \"axis\" | \"button\", \"name\" }` \
         (`axis` and `button` need an Input action `name`; `button` is true while held), \
         or `{ \"get\": \"index\" }` inside a `repeat`: the innermost Repeat's run, counting from 1; \
         or `{ \"input\": name }` inside a function: that run's value for the input; \
         or `{ \"component\", \"field\", \"target\" }`, a component's property (see Component properties). \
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
    out.push_str(
        "\n`button_pressed`, `button_released` and `button_triggered` read the same recorded input \
         as Lua's `host.button(action).pressed`, `.released` and `.triggered`, so a replay or \
         Play Check runs them the same way. A button in a control set that is off does not fire. `action` must name \
         a button Input action; an unknown name stops the script with an error naming it.\n\n\
         `game_variable_changed` runs once on the tick after a script's change to the value \
         took effect. Several changes in one tick run it once; setting the value it already \
         has does not run it.\n",
    );
    calc_reference(&mut out);
    property::reference(&mut out);
    out.push_str("\n## Actions\n\nEach action is `{ \"do\", ... }`.\n\n");
    table(&mut out, ACTIONS, "do");
    out.push_str(
        "\n`for_each_tagged` takes one snapshot of matching objects when the loop begins. \
         Its body runs in scene order and skips an empty result. Use `\"$current\"` as a `target` \
         within that body. A nested loop uses its own Current Object until it ends. Waits pause \
         the event's sequence and keep the original membership. Actions targeting a removed \
         Current Object are skipped.\n\n\
         `repeat` and `while` share one limit: their actions run at most 10000 times in all \
         each time an event runs, in one tick. At the limit the loop stops, the event goes on \
         after it, and the Console shows one warning for that loop, such as \
         `On Update › While (events[0].actions[1]): stopped after 10000 loop steps in one tick`. \
         A `wait` inside starts the count again. Loops can be inside one another at most 8 deep; \
         a file with more is refused with the path to the ninth.\n\n\
         The generated Lua starts with a `-- Generated from` comment and marks each action with \
         `-- events[E].actions[N]`, so a Console error line can be traced back to the file.\n",
    );
    out.push_str(call::REFERENCE);
    out
}

// ---------------------------------------------------------------------------
// The typed model
// ---------------------------------------------------------------------------

/// A whole `.vscript` file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VisualScript {
    pub variables: Vec<Variable>,
    /// Actions with typed inputs that `run_function` runs.
    pub functions: Vec<Function>,
    /// Nodes whose spec is in [`EVENTS`].
    pub events: Vec<Node>,
}

/// A named list of actions with typed inputs.
#[derive(Clone, Debug, PartialEq)]
pub struct Function {
    pub name: String,
    pub inputs: Vec<FunctionInput>,
    pub actions: Vec<Node>,
}

/// One input of a function: `{ "name": "count", "type": "number" }`.
#[derive(Clone, Debug, PartialEq)]
pub struct FunctionInput {
    pub name: String,
    /// Number, Boolean, Text or Vector.
    pub ty: VariableType,
}

/// One input's value in a `run_function` action: `{ "name", "value" }`.
#[derive(Clone, Debug, PartialEq)]
pub struct InputValue {
    pub name: String,
    pub value: Expr,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Variable {
    pub name: String,
    pub value: VariableValue,
}

/// A variable's type and default.
#[derive(Clone, Debug, PartialEq)]
pub enum VariableValue {
    Number(f64),
    Bool(bool),
    Text(String),
    Vector([f64; 3]),
    Object,
    Sound,
    Prefab,
}

impl VariableValue {
    pub fn ty(&self) -> VariableType {
        match self {
            Self::Number(_) => VariableType::Number,
            Self::Bool(_) => VariableType::Boolean,
            Self::Text(_) => VariableType::Text,
            Self::Vector(_) => VariableType::Vector,
            Self::Object => VariableType::Object,
            Self::Sound => VariableType::Sound,
            Self::Prefab => VariableType::Prefab,
        }
    }
}

/// An event or an action: its spec and one optional argument per field.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub spec: &'static Spec,
    /// One entry per `spec.fields`; `None` when the key is absent.
    pub args: Vec<Option<Arg>>,
    /// Which node this is while it is edited: kept by a clone and a move,
    /// never written to the file and never part of a comparison.
    pub id: NodeId,
}

/// See [`Node::id`]. Every parsed or added node has its own.
#[derive(Clone, Copy, Debug)]
pub struct NodeId(u64);

impl NodeId {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        Self(NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
    }

    pub fn get(self) -> u64 {
        self.0
    }
}

impl PartialEq for NodeId {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// The value of one key.
#[derive(Clone, Debug, PartialEq)]
pub enum Arg {
    /// Vector, Number, Bool, Text and Value keys.
    Value(Expr),
    /// Target, Variable and Name keys.
    Name(String),
    Condition(Condition),
    Actions(Vec<Node>),
    /// The Inputs key of `run_function`.
    Inputs(Vec<InputValue>),
    /// The arguments of `call_script_function`.
    Values(Vec<Expr>),
}

/// A value: a literal, a variable or something read from the game.
#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Number(f64),
    Bool(bool),
    Text(String),
    Vector(Box<[Expr; 3]>),
    Var(String),
    /// One of the project's Game Variables, read when the script runs:
    /// `{ "game": name, "type": "number" }`. The type is one of Number,
    /// Boolean and Text, and the running game checks it.
    Game(String, VariableType),
    /// A property of a component on an object:
    /// `{ "component": "light", "field": "intensity", "target": "lamp" }`.
    Property(Box<PropertyRead>),
    Get(Get),
    /// A calculation: `{ "calc": "add", "args": [a, b] }`.
    Calc(Box<Calc>),
    /// The value of an input of the function the value is in:
    /// `{ "input": "count" }`.
    Input(String),
}

impl Expr {
    pub fn vector(values: [f64; 3]) -> Self {
        Self::Vector(Box::new(values.map(Expr::Number)))
    }
}

/// A Component Property value. The names are checked against
/// [`RUNTIME_FIELDS`] when the script compiles.
#[derive(Clone, Debug, PartialEq)]
pub struct PropertyRead {
    /// The component's `type`, such as `light`.
    pub component: String,
    /// The field, such as `intensity`.
    pub field: String,
    /// `self` when absent, as an action's `target`.
    pub target: Option<String>,
}

impl PropertyRead {
    /// The row this value reads, if its names are in the list.
    pub fn row(&self) -> Option<&'static RuntimeField> {
        runtime_field(&self.component, &self.field)
    }
}

/// A value read from the game: `{ "get": ... }`.
#[derive(Clone, Debug, PartialEq)]
pub enum Get {
    /// The tick length, `dt`.
    TickLength,
    Time,
    /// An Input action's axis.
    Axis(String),
    /// Whether an Input action's button is held.
    Button(String),
    /// The innermost Repeat's run, counting from 1.
    Index,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Condition {
    Compare {
        left: Expr,
        op: Op,
        right: Expr,
    },
    /// A Boolean value.
    Value(Expr),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl Op {
    pub const ALL: [Self; 6] = [Self::Eq, Self::Ne, Self::Lt, Self::Le, Self::Gt, Self::Ge];

    /// The operator as written in the file.
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Eq => "==",
            Self::Ne => "!=",
            Self::Lt => "<",
            Self::Le => "<=",
            Self::Gt => ">",
            Self::Ge => ">=",
        }
    }

    fn lua(self) -> &'static str {
        match self {
            Self::Ne => "~=",
            op => op.symbol(),
        }
    }
}

pub fn event_spec(name: &str) -> Option<&'static Spec> {
    EVENTS.iter().find(|spec| spec.name == name)
}

pub fn action_spec(name: &str) -> Option<&'static Spec> {
    ACTIONS.iter().find(|spec| spec.name == name)
}

impl Node {
    /// A new event or action with every required key at its default.
    pub fn new(spec: &'static Spec) -> Self {
        Self {
            spec,
            args: spec
                .fields
                .iter()
                .map(|field| field.required.then(|| field.kind.default_arg()))
                .collect(),
            id: NodeId::new(),
        }
    }

    pub fn arg(&self, key: &str) -> Option<&Arg> {
        let index = self.spec.fields.iter().position(|field| field.key == key)?;
        self.args.get(index)?.as_ref()
    }

    fn name(&self, key: &str) -> Option<&str> {
        match self.arg(key) {
            Some(Arg::Name(name)) => Some(name),
            _ => None,
        }
    }

    fn actions(&self, key: &str) -> Option<&[Node]> {
        match self.arg(key) {
            Some(Arg::Actions(actions)) => Some(actions),
            _ => None,
        }
    }

    /// The node's required keys, all present with the right kind of value.
    fn check(&self, path: &str, head: &str) -> Result<()> {
        for (field, arg) in self.spec.fields.iter().zip(&self.args) {
            let fits = match (field.kind, arg) {
                (_, None) if field.required => {
                    return Err(at(
                        path,
                        format!("{head} {:?} needs \"{}\"", self.spec.name, field.key),
                    ))
                }
                (_, None) => true,
                (
                    FieldKind::Vector
                    | FieldKind::Number
                    | FieldKind::Bool
                    | FieldKind::Text
                    | FieldKind::Value,
                    Some(Arg::Value(_)),
                )
                | (
                    FieldKind::Target
                    | FieldKind::Variable(_)
                    | FieldKind::GameVariable
                    | FieldKind::Component
                    | FieldKind::Property
                    | FieldKind::Name
                    | FieldKind::Function
                    | FieldKind::ScriptFunction,
                    Some(Arg::Name(_)),
                )
                | (FieldKind::Condition, Some(Arg::Condition(_)))
                | (FieldKind::Actions, Some(Arg::Actions(_)))
                | (FieldKind::Inputs, Some(Arg::Inputs(_)))
                | (FieldKind::Values, Some(Arg::Values(_))) => true,
                _ => false,
            };
            if !fits {
                return Err(at(
                    &format!("{path}.{}", field.key),
                    "has the wrong kind of value",
                ));
            }
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Parsing: the file's shape, checked from the field kinds
// ---------------------------------------------------------------------------

impl VisualScript {
    /// Read a `.vscript` file. This checks its shape; [`Self::compile`]
    /// checks names and types.
    pub fn parse(json: &str) -> Result<Self> {
        let root: Value = serde_json::from_str(json)
            .map_err(|failure| error(format!("not valid JSON: {failure}")))?;
        let root = object("file", &root)?;
        known_keys("file", root, &["variables", "functions", "events"])?;
        let mut script = Self::default();
        if let Some(variables) = root.get("variables") {
            for (index, variable) in array("variables", variables)?.iter().enumerate() {
                script
                    .variables
                    .push(parse_variable(&format!("variables[{index}]"), variable)?);
            }
        }
        if let Some(functions) = root.get("functions") {
            for (index, function) in array("functions", functions)?.iter().enumerate() {
                script
                    .functions
                    .push(parse_function(&format!("functions[{index}]"), function)?);
            }
        }
        let events = root
            .get("events")
            .ok_or_else(|| at("file", "needs an \"events\" list"))?;
        for (index, event) in array("events", events)?.iter().enumerate() {
            script
                .events
                .push(parse_node(&format!("events[{index}]"), event, "on", 0)?);
        }
        Ok(script)
    }
}

fn parse_variable(path: &str, value: &Value) -> Result<Variable> {
    let map = object(path, value)?;
    known_keys(path, map, &["name", "value", "type"])?;
    let name = map
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            at(
                &format!("{path}.name"),
                "expected a variable name in quotes",
            )
        })?
        .to_owned();
    let value = match (map.get("value"), map.get("type")) {
        (Some(value), None) => {
            let path = format!("{path}.value");
            match value {
                Value::Number(number) => VariableValue::Number(
                    number
                        .as_f64()
                        .ok_or_else(|| at(&path, "number out of range"))?,
                ),
                Value::Bool(flag) => VariableValue::Bool(*flag),
                Value::String(text) => VariableValue::Text(text.clone()),
                Value::Array(items) if items.len() == 3 && items.iter().all(Value::is_number) => {
                    VariableValue::Vector(
                        [0, 1, 2].map(|index| items[index].as_f64().unwrap_or(0.0)),
                    )
                }
                _ => {
                    return Err(at(
                        &path,
                        "a default is a number, Boolean, text or three numbers",
                    ))
                }
            }
        }
        (None, Some(kind)) => match kind.as_str() {
            Some("object") => VariableValue::Object,
            Some("sound") => VariableValue::Sound,
            Some("prefab") => VariableValue::Prefab,
            _ => {
                return Err(at(
                    &format!("{path}.type"),
                    "expected \"object\", \"sound\" or \"prefab\"",
                ))
            }
        },
        _ => return Err(at(path, "needs either \"value\" or \"type\"")),
    };
    Ok(Variable { name, value })
}

fn parse_function(path: &str, value: &Value) -> Result<Function> {
    let map = object(path, value)?;
    known_keys(path, map, &["name", "inputs", "actions"])?;
    let name = map
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            at(
                &format!("{path}.name"),
                "expected a function name in quotes",
            )
        })?
        .to_owned();
    let mut inputs = Vec::new();
    if let Some(list) = map.get("inputs") {
        for (index, input) in array(&format!("{path}.inputs"), list)?.iter().enumerate() {
            let path = format!("{path}.inputs[{index}]");
            let input = object(&path, input)?;
            known_keys(&path, input, &["name", "type"])?;
            let name = input
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| at(&format!("{path}.name"), "expected an input name in quotes"))?
                .to_owned();
            let ty = input
                .get("type")
                .and_then(Value::as_str)
                .and_then(|name| {
                    VariableType::INPUTS
                        .iter()
                        .copied()
                        .find(|ty| ty.file_name() == name)
                })
                .ok_or_else(|| {
                    at(
                        &format!("{path}.type"),
                        "expected \"number\", \"boolean\", \"text\" or \"vector\"",
                    )
                })?;
            inputs.push(FunctionInput { name, ty });
        }
    }
    let actions = map
        .get("actions")
        .ok_or_else(|| at(path, "a function needs \"actions\""))?;
    let actions = array(&format!("{path}.actions"), actions)?
        .iter()
        .enumerate()
        .map(|(index, action)| parse_node(&format!("{path}.actions[{index}]"), action, "do", 0))
        .collect::<Result<_>>()?;
    Ok(Function {
        name,
        inputs,
        actions,
    })
}

/// An event (`head` is `on`) or an action (`do`) at this action depth.
fn parse_node(path: &str, value: &Value, head: &str, depth: usize) -> Result<Node> {
    if depth > MAX_DEPTH {
        return Err(at(path, "nested too deeply"));
    }
    let map = object(path, value)?;
    let (specs, what) = if head == "on" {
        (EVENTS, "event")
    } else {
        (ACTIONS, "action")
    };
    let name = map.get(head).and_then(Value::as_str).ok_or_else(|| {
        at(
            &format!("{path}.{head}"),
            format!("expected an {what} name in quotes"),
        )
    })?;
    let spec = specs.iter().find(|spec| spec.name == name).ok_or_else(|| {
        at(
            &format!("{path}.{head}"),
            format!(
                "unknown {what} {name:?}; expected one of {}",
                specs
                    .iter()
                    .map(|spec| spec.name)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        )
    })?;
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
    // An event's actions are at depth 0, an action's at one deeper.
    let inner = if head == "on" { 0 } else { depth + 1 };
    let mut args = Vec::with_capacity(spec.fields.len());
    for field in spec.fields {
        let path = format!("{path}.{}", field.key);
        args.push(
            map.get(field.key)
                .map(|value| parse_arg(&path, value, field.kind, depth, inner))
                .transpose()?,
        );
    }
    Ok(Node {
        spec,
        args,
        id: NodeId::new(),
    })
}

fn parse_arg(
    path: &str,
    value: &Value,
    kind: FieldKind,
    depth: usize,
    inner: usize,
) -> Result<Arg> {
    Ok(match kind {
        FieldKind::Vector
        | FieldKind::Number
        | FieldKind::Bool
        | FieldKind::Text
        | FieldKind::Value => Arg::Value(parse_expr(path, value, depth)?),
        FieldKind::Target | FieldKind::Variable(_) | FieldKind::GameVariable => Arg::Name(
            value
                .as_str()
                .ok_or_else(|| at(path, "expected a variable name in quotes"))?
                .to_owned(),
        ),
        FieldKind::Name
        | FieldKind::Component
        | FieldKind::Property
        | FieldKind::Function
        | FieldKind::ScriptFunction => Arg::Name(
            value
                .as_str()
                .ok_or_else(|| at(path, "expected a name in quotes"))?
                .to_owned(),
        ),
        FieldKind::Values => Arg::Values(call::parse_values(path, value, depth)?),
        FieldKind::Inputs => Arg::Inputs(
            array(path, value)?
                .iter()
                .enumerate()
                .map(|(index, input)| {
                    let path = format!("{path}[{index}]");
                    let map = object(&path, input)?;
                    known_keys(&path, map, &["name", "value"])?;
                    let name = map
                        .get("name")
                        .and_then(Value::as_str)
                        .ok_or_else(|| {
                            at(&format!("{path}.name"), "expected an input name in quotes")
                        })?
                        .to_owned();
                    let value = map
                        .get("value")
                        .ok_or_else(|| at(&path, "needs \"value\""))?;
                    let value = parse_expr(&format!("{path}.value"), value, depth + 1)?;
                    Ok(InputValue { name, value })
                })
                .collect::<Result<_>>()?,
        ),
        FieldKind::Condition => Arg::Condition(parse_condition(path, value)?),
        FieldKind::Actions => Arg::Actions(
            array(path, value)?
                .iter()
                .enumerate()
                .map(|(index, action)| parse_node(&format!("{path}[{index}]"), action, "do", inner))
                .collect::<Result<_>>()?,
        ),
    })
}

fn parse_expr(path: &str, value: &Value, depth: usize) -> Result<Expr> {
    if depth > MAX_DEPTH {
        return Err(at(path, "nested too deeply"));
    }
    Ok(match value {
        Value::Number(number) => Expr::Number(
            number
                .as_f64()
                .ok_or_else(|| at(path, "number out of range"))?,
        ),
        Value::Bool(flag) => Expr::Bool(*flag),
        Value::String(text) => Expr::Text(text.clone()),
        Value::Array(items) => {
            if items.len() != 3 {
                return Err(at(path, "a vector is [x, y, z]"));
            }
            let item =
                |index: usize| parse_expr(&format!("{path}[{index}]"), &items[index], depth + 1);
            Expr::Vector(Box::new([item(0)?, item(1)?, item(2)?]))
        }
        Value::Object(map) if map.contains_key("var") => {
            known_keys(path, map, &["var"])?;
            Expr::Var(
                map["var"]
                    .as_str()
                    .ok_or_else(|| {
                        at(&format!("{path}.var"), "expected a variable name in quotes")
                    })?
                    .to_owned(),
            )
        }
        Value::Object(map) if map.contains_key("input") => {
            known_keys(path, map, &["input"])?;
            Expr::Input(
                map["input"]
                    .as_str()
                    .ok_or_else(|| {
                        at(&format!("{path}.input"), "expected an input name in quotes")
                    })?
                    .to_owned(),
            )
        }
        Value::Object(map) if map.contains_key("game") => {
            known_keys(path, map, &["game", "type"])?;
            let name = map["game"]
                .as_str()
                .ok_or_else(|| {
                    at(
                        &format!("{path}.game"),
                        "expected a Game Variable name in quotes",
                    )
                })?
                .to_owned();
            let ty = map
                .get("type")
                .and_then(Value::as_str)
                .and_then(game_type)
                .ok_or_else(|| {
                    at(
                        &format!("{path}.type"),
                        "expected \"number\", \"boolean\" or \"text\"",
                    )
                })?;
            Expr::Game(name, ty)
        }
        Value::Object(map) if map.contains_key("component") => {
            known_keys(path, map, &["component", "field", "target"])?;
            let text = |key: &str, required: bool| -> Result<Option<String>> {
                match map.get(key) {
                    None if !required => Ok(None),
                    Some(Value::String(text)) => Ok(Some(text.clone())),
                    None => Err(at(path, format!("needs \"{key}\""))),
                    Some(_) => Err(at(&format!("{path}.{key}"), "expected a name in quotes")),
                }
            };
            Expr::Property(Box::new(PropertyRead {
                component: text("component", true)?.unwrap_or_default(),
                field: text("field", true)?.unwrap_or_default(),
                target: text("target", false)?,
            }))
        }
        Value::Object(map) if map.contains_key("get") => {
            known_keys(path, map, &["get", "name"])?;
            let name = || {
                map.get("name")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .ok_or_else(|| at(&format!("{path}.name"), "expected a name in quotes"))
            };
            Expr::Get(match map["get"].as_str().unwrap_or_default() {
                "index" => {
                    known_keys(path, map, &["get"])?;
                    Get::Index
                }
                get @ ("dt" | "time") => {
                    known_keys(path, map, &["get"])?;
                    if get == "dt" {
                        Get::TickLength
                    } else {
                        Get::Time
                    }
                }
                "axis" => Get::Axis(name()?),
                "button" => Get::Button(name()?),
                _ => {
                    return Err(at(
                        &format!("{path}.get"),
                        "expected \"dt\", \"time\", \"axis\", \"button\" or \"index\"",
                    ))
                }
            })
        }
        Value::Object(map) if map.contains_key("calc") => {
            known_keys(path, map, &["calc", "args"])?;
            let op = map["calc"]
                .as_str()
                .and_then(CalcOp::from_name)
                .ok_or_else(|| {
                    at(
                        &format!("{path}.calc"),
                        format!(
                            "expected one of {}",
                            CalcOp::ALL.map(CalcOp::name).join(", ")
                        ),
                    )
                })?;
            let args = map.get("args").ok_or_else(|| at(path, "needs \"args\""))?;
            let args = array(&format!("{path}.args"), args)?;
            if args.len() != op.arity() {
                return Err(at(
                    &format!("{path}.args"),
                    format!("{:?} takes {} values", op.name(), op.arity()),
                ));
            }
            let args = args
                .iter()
                .enumerate()
                .map(|(index, arg)| parse_expr(&format!("{path}.args[{index}]"), arg, depth + 1))
                .collect::<Result<_>>()?;
            Expr::Calc(Box::new(Calc { op, args }))
        }
        Value::Object(_) => return Err(at(
            path,
            "a value object needs \"var\", \"game\", \"component\", \"get\", \"calc\" or \"input\"",
        )),
        Value::Null => return Err(at(path, "null is not a value")),
    })
}

/// The type a Game Variable value names: `number`, `boolean` or `text`.
pub fn game_type(name: &str) -> Option<VariableType> {
    match name {
        "number" => Some(VariableType::Number),
        "boolean" => Some(VariableType::Boolean),
        "text" => Some(VariableType::Text),
        _ => None,
    }
}

/// The file's name for a Game Variable type; a type a Game Variable cannot
/// have is written as `number`.
pub fn game_type_name(ty: VariableType) -> &'static str {
    match ty {
        VariableType::Boolean => "boolean",
        VariableType::Text => "text",
        _ => "number",
    }
}

fn parse_condition(path: &str, value: &Value) -> Result<Condition> {
    let Some(map) = value.as_object().filter(|map| map.contains_key("op")) else {
        return Ok(Condition::Value(parse_expr(path, value, 0)?));
    };
    known_keys(path, map, &["left", "op", "right"])?;
    let side = |key: &str| {
        map.get(key)
            .ok_or_else(|| at(path, format!("needs \"{key}\"")))
            .and_then(|value| parse_expr(&format!("{path}.{key}"), value, 0))
    };
    let left = side("left")?;
    let right = side("right")?;
    let op = map["op"]
        .as_str()
        .and_then(|symbol| Op::ALL.into_iter().find(|op| op.symbol() == symbol))
        .ok_or_else(|| at(&format!("{path}.op"), "expected ==, !=, <, <=, > or >="))?;
    Ok(Condition::Compare { left, op, right })
}

// ---------------------------------------------------------------------------
// Writing the file back
// ---------------------------------------------------------------------------

impl VisualScript {
    /// The file text: keys in table order, two-space indent, one variable
    /// and one action per line, ending with a newline.
    pub fn to_json(&self) -> String {
        let mut out = String::from("{\n");
        if !self.variables.is_empty() {
            out.push_str("  \"variables\": [\n");
            for (index, variable) in self.variables.iter().enumerate() {
                let _ = write!(out, "    {{ \"name\": {}, ", json_string(&variable.name));
                match &variable.value {
                    VariableValue::Number(number) => {
                        let _ = write!(out, "\"value\": {}", json_number(*number));
                    }
                    VariableValue::Bool(flag) => {
                        let _ = write!(out, "\"value\": {flag}");
                    }
                    VariableValue::Text(text) => {
                        let _ = write!(out, "\"value\": {}", json_string(text));
                    }
                    VariableValue::Vector(values) => {
                        let _ = write!(
                            out,
                            "\"value\": [{}, {}, {}]",
                            json_number(values[0]),
                            json_number(values[1]),
                            json_number(values[2])
                        );
                    }
                    VariableValue::Object => out.push_str("\"type\": \"object\""),
                    VariableValue::Sound => out.push_str("\"type\": \"sound\""),
                    VariableValue::Prefab => out.push_str("\"type\": \"prefab\""),
                }
                out.push_str(" }");
                out.push_str(if index + 1 < self.variables.len() {
                    ",\n"
                } else {
                    "\n"
                });
            }
            out.push_str("  ],\n");
        }
        if !self.functions.is_empty() {
            out.push_str("  \"functions\": [\n");
            for (index, function) in self.functions.iter().enumerate() {
                let _ = write!(
                    out,
                    "    {{\n      \"name\": {},\n",
                    json_string(&function.name)
                );
                if !function.inputs.is_empty() {
                    out.push_str("      \"inputs\": [");
                    for (number, input) in function.inputs.iter().enumerate() {
                        if number > 0 {
                            out.push_str(", ");
                        }
                        let _ = write!(
                            out,
                            "{{ \"name\": {}, \"type\": \"{}\" }}",
                            json_string(&input.name),
                            input.ty.file_name()
                        );
                    }
                    out.push_str("],\n");
                }
                out.push_str("      \"actions\": ");
                write_nodes(&mut out, &function.actions, 3, "do");
                out.push_str(if index + 1 < self.functions.len() {
                    "\n    },\n"
                } else {
                    "\n    }\n"
                });
            }
            out.push_str("  ],\n");
        }
        out.push_str("  \"events\": ");
        write_nodes(&mut out, &self.events, 1, "on");
        out.push_str("\n}\n");
        out
    }
}

fn json_string(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_else(|_| "\"\"".into())
}

fn json_number(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{}", value as i64)
    } else {
        serde_json::Number::from_f64(value).map_or_else(|| "0".into(), |number| number.to_string())
    }
}

fn write_nodes(out: &mut String, nodes: &[Node], level: usize, head: &str) {
    if nodes.is_empty() {
        out.push_str("[]");
        return;
    }
    out.push_str("[\n");
    for (index, node) in nodes.iter().enumerate() {
        out.push_str(&"  ".repeat(level + 1));
        write_node(out, node, level + 1, head);
        out.push_str(if index + 1 < nodes.len() { ",\n" } else { "\n" });
    }
    out.push_str(&"  ".repeat(level));
    out.push(']');
}

/// A node without action lists on one line; one with them over several.
fn write_node(out: &mut String, node: &Node, level: usize, head: &str) {
    let multiline = node
        .args
        .iter()
        .any(|arg| matches!(arg, Some(Arg::Actions(_))));
    let (open, gap, close) = if multiline {
        (
            "{\n".to_owned() + &"  ".repeat(level + 1),
            ",\n".to_owned() + &"  ".repeat(level + 1),
            "\n".to_owned() + &"  ".repeat(level) + "}",
        )
    } else {
        ("{ ".to_owned(), ", ".to_owned(), " }".to_owned())
    };
    let _ = write!(out, "{open}\"{head}\": {}", json_string(node.spec.name));
    for (field, arg) in node.spec.fields.iter().zip(&node.args) {
        let Some(arg) = arg else { continue };
        let _ = write!(out, "{gap}\"{}\": ", field.key);
        match arg {
            Arg::Value(expr) => write_expr(out, expr),
            Arg::Name(name) => out.push_str(&json_string(name)),
            Arg::Condition(Condition::Value(expr)) => write_expr(out, expr),
            Arg::Condition(Condition::Compare { left, op, right }) => {
                out.push_str("{ \"left\": ");
                write_expr(out, left);
                let _ = write!(out, ", \"op\": \"{}\", \"right\": ", op.symbol());
                write_expr(out, right);
                out.push_str(" }");
            }
            Arg::Actions(actions) => write_nodes(out, actions, level + 1, "do"),
            Arg::Values(values) => call::write_values(out, values),
            Arg::Inputs(inputs) => {
                out.push('[');
                for (index, input) in inputs.iter().enumerate() {
                    if index > 0 {
                        out.push_str(", ");
                    }
                    let _ = write!(
                        out,
                        "{{ \"name\": {}, \"value\": ",
                        json_string(&input.name)
                    );
                    write_expr(out, &input.value);
                    out.push_str(" }");
                }
                out.push(']');
            }
        }
    }
    out.push_str(&close);
}

fn write_expr(out: &mut String, expr: &Expr) {
    match expr {
        Expr::Number(number) => out.push_str(&json_number(*number)),
        Expr::Bool(flag) => {
            let _ = write!(out, "{flag}");
        }
        Expr::Text(text) => out.push_str(&json_string(text)),
        Expr::Vector(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                write_expr(out, item);
            }
            out.push(']');
        }
        Expr::Var(name) => {
            let _ = write!(out, "{{ \"var\": {} }}", json_string(name));
        }
        Expr::Input(name) => {
            let _ = write!(out, "{{ \"input\": {} }}", json_string(name));
        }
        Expr::Game(name, ty) => {
            let _ = write!(
                out,
                "{{ \"game\": {}, \"type\": \"{}\" }}",
                json_string(name),
                game_type_name(*ty)
            );
        }
        Expr::Property(read) => {
            let _ = write!(
                out,
                "{{ \"component\": {}, \"field\": {}",
                json_string(&read.component),
                json_string(&read.field)
            );
            if let Some(target) = &read.target {
                let _ = write!(out, ", \"target\": {}", json_string(target));
            }
            out.push_str(" }");
        }
        Expr::Get(get) => match get {
            Get::TickLength => out.push_str("{ \"get\": \"dt\" }"),
            Get::Time => out.push_str("{ \"get\": \"time\" }"),
            Get::Index => out.push_str("{ \"get\": \"index\" }"),
            Get::Axis(name) => {
                let _ = write!(
                    out,
                    "{{ \"get\": \"axis\", \"name\": {} }}",
                    json_string(name)
                );
            }
            Get::Button(name) => {
                let _ = write!(
                    out,
                    "{{ \"get\": \"button\", \"name\": {} }}",
                    json_string(name)
                );
            }
        },
        Expr::Calc(calc) => {
            let _ = write!(
                out,
                "{{ \"calc\": {}, \"args\": [",
                json_string(calc.op.name())
            );
            for (index, arg) in calc.args.iter().enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                write_expr(out, arg);
            }
            out.push_str("] }");
        }
    }
}

// ---------------------------------------------------------------------------
// Project files
// ---------------------------------------------------------------------------

fn project_path(
    project_root: &std::path::Path,
    source: &str,
) -> Result<(std::path::PathBuf, std::path::PathBuf)> {
    if !source.starts_with("Assets/")
        || !is_visual_script(source)
        || source.split('/').any(|part| part.starts_with('.'))
    {
        return Err(error("Choose a .vscript file in Assets."));
    }
    let root = std::fs::canonicalize(project_root)?;
    let path = crate::confined_path(&root, source, false)?;
    Ok((root, path))
}

/// Read a project's `.vscript` file as text.
pub fn read_project_visual_script(project_root: &std::path::Path, source: &str) -> Result<String> {
    let (_, path) = project_path(project_root, source)?;
    String::from_utf8(crate::read_bounded(&path, MAX_LUA_SOURCE_BYTES)?)
        .map_err(|_| error("Visual Script source must be UTF-8"))
}

/// Digest of the original UTF-8 file, including its formatting and line endings.
pub fn source_digest(text: &str) -> String {
    crate::digest(text.as_bytes())
}

pub const SOURCE_CHANGED: &str = "The Visual Script file changed since it was opened. Reload the file to use the latest version.";

/// Replace a Visual Script only if its original source still matches the caller's snapshot.
pub fn replace_project_visual_script(
    project_root: &std::path::Path,
    source: &str,
    expected_digest: &str,
    text: &str,
) -> Result<()> {
    write_visual_script(project_root, source, Some(expected_digest), text)
}

/// Guard publication against a replaced catalog, stale source or closed project.
pub fn replace_catalog_visual_script(
    store: &crate::AssetStore,
    source: &str,
    expected_digest: &str,
    text: &str,
    active: impl Fn() -> bool,
) -> Result<()> {
    validate_source_text(text)?;
    store.with_current_catalog(|| {
        let (_, path) = project_path(store.root(), source)?;
        publish_visual_script(&path, Some(expected_digest), text, active)
    })
}

/// Replace a project's `.vscript` file in one step with text that compiles.
pub fn write_project_visual_script(
    project_root: &std::path::Path,
    source: &str,
    text: &str,
) -> Result<()> {
    write_visual_script(project_root, source, None, text)
}

fn write_visual_script(
    project_root: &std::path::Path,
    source: &str,
    expected_digest: Option<&str>,
    text: &str,
) -> Result<()> {
    validate_source_text(text)?;
    let (root, path) = project_path(project_root, source)?;
    let _lock = crate::lock(&root)?;
    publish_visual_script(&path, expected_digest, text, || true)
}

fn validate_source_text(text: &str) -> Result<()> {
    if text.len() > MAX_LUA_SOURCE_BYTES {
        return Err(error(format!(
            "the file is over {MAX_LUA_SOURCE_BYTES} bytes"
        )));
    }
    let script = VisualScript::parse(text)?;
    script.compile()?;
    property::check_ranges(&script)
}

fn publish_visual_script(
    path: &std::path::Path,
    expected_digest: Option<&str>,
    text: &str,
    active: impl Fn() -> bool,
) -> Result<()> {
    if let Some(expected) = expected_digest {
        let current = crate::read_bounded(path, MAX_LUA_SOURCE_BYTES)?;
        if crate::digest(&current) != expected {
            return Err(error(SOURCE_CHANGED));
        }
    }
    if !active() {
        return Err(error(
            "The project closed before the Visual Script could be saved.",
        ));
    }
    crate::atomic_write(path.parent().expect("inside Assets"), path, text.as_bytes())
}

// ---------------------------------------------------------------------------
// Compiling to Lua: names and types
// ---------------------------------------------------------------------------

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
    current: bool,
    indent: usize,
    /// Repeat and While actions this one is inside.
    loops: usize,
    /// Whether the event counts loop steps in `steps`.
    counted: bool,
}

impl Scope {
    fn new(other: bool, indent: usize) -> Self {
        Self {
            other,
            current: false,
            indent,
            loops: 0,
            counted: false,
        }
    }
}

struct Compiler {
    vars: Vec<(String, Ty)>,
    /// Repeat actions the value being compiled is inside.
    repeats: std::cell::Cell<usize>,
    /// The event being compiled, in words: `On Update`.
    event: String,
    /// Whether the Lua needs `warn_once`.
    warns: std::cell::Cell<bool>,
    /// Calculations the value being compiled is inside.
    calcs: std::cell::Cell<usize>,
    /// Whether the Lua needs the calculation helpers.
    calculates: std::cell::Cell<bool>,
    /// Whether the Lua reads a Game Variable with `game`.
    games: std::cell::Cell<bool>,
    /// The action being compiled, in words: `Set Variable`.
    action: std::cell::Cell<&'static str>,
    /// Whether the action being compiled can use `other` and `$current`,
    /// so its values can check a Component Property's target.
    scope: std::cell::Cell<(bool, bool)>,
    /// Whether the Lua reads or sets a component property.
    properties: std::cell::Cell<bool>,
    /// Whether the Lua assigns a component property with `set_field`.
    assigns: std::cell::Cell<bool>,
    /// Whether the Lua rounds a whole number with `whole`.
    wholes: std::cell::Cell<bool>,
    /// Whether the Lua calls a script's function with `call_function`.
    calls: std::cell::Cell<bool>,
    /// Whether the Lua keeps a call's result with `call_result`.
    results: std::cell::Cell<bool>,
    /// The file's functions, for `run_function`.
    functions: Vec<FunctionInfo>,
    /// The inputs of the function being compiled; `None` in an event.
    inputs: Option<Vec<(String, Ty)>>,
    /// Where each action's Lua is.
    marks: Marks,
}

/// What a `run_function` action needs to know about a function.
struct FunctionInfo {
    name: String,
    inputs: Vec<(String, Ty)>,
    /// Whether it waits, itself or in a function it runs.
    waits: bool,
    /// Whether it loops, itself or in a function it runs.
    loops: bool,
}

impl From<VariableType> for Ty {
    fn from(ty: VariableType) -> Self {
        match ty {
            VariableType::Number => Ty::Number,
            VariableType::Boolean => Ty::Bool,
            VariableType::Text => Ty::Text,
            VariableType::Vector => Ty::Vector,
            VariableType::Object => Ty::Object,
            VariableType::Sound => Ty::Sound,
            VariableType::Prefab => Ty::Prefab,
        }
    }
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

fn name<'a>(path: &str, text: Option<&'a str>) -> Result<&'a str> {
    let text = text.ok_or_else(|| at(path, "expected a name in quotes"))?;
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

/// Whether `text` is a valid variable name: up to 64 letters, digits and
/// `_`, not starting with a digit, and not a Lua keyword. Game Variables
/// use the same rule.
pub fn is_variable_name(text: &str) -> bool {
    let mut bytes = text.bytes();
    bytes
        .next()
        .is_some_and(|first| first == b'_' || first.is_ascii_alphabetic())
        && bytes.all(|byte| byte == b'_' || byte.is_ascii_alphanumeric())
        && text.len() <= 64
        && !KEYWORDS.contains(&text)
}

fn variable_name(path: &str, text: &str) -> Result<String> {
    if !is_variable_name(text) {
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
    VisualScript::parse(json)?.compile()
}

impl VisualScript {
    /// The Lua for this script, or the first name or type mistake with the
    /// path to it.
    pub fn compile(&self) -> Result<String> {
        self.compile_with_lines().map(|(text, _)| text)
    }

    /// The Lua, and which of its lines each action became.
    pub fn compile_with_lines(&self) -> Result<(String, ActionLines)> {
        let mut compiler = Compiler {
            vars: Vec::new(),
            repeats: std::cell::Cell::new(0),
            event: String::new(),
            warns: std::cell::Cell::new(false),
            calcs: std::cell::Cell::new(0),
            calculates: std::cell::Cell::new(false),
            games: std::cell::Cell::new(false),
            action: std::cell::Cell::new(""),
            scope: std::cell::Cell::new((false, false)),
            properties: std::cell::Cell::new(false),
            assigns: std::cell::Cell::new(false),
            wholes: std::cell::Cell::new(false),
            calls: std::cell::Cell::new(false),
            results: std::cell::Cell::new(false),
            functions: Vec::new(),
            inputs: None,
            marks: Marks::default(),
        };
        let mut properties = String::new();
        let mut state = String::new();
        for (index, variable) in self.variables.iter().enumerate() {
            let path = format!("variables[{index}]");
            let name = variable_name(&format!("{path}.name"), &variable.name)?;
            if compiler.vars.iter().any(|(known, _)| *known == name) {
                return Err(at(
                    &format!("{path}.name"),
                    format!("{name:?} is declared twice"),
                ));
            }
            let (default, ty) = default(&format!("{path}.value"), &variable.value)?;
            let _ = writeln!(properties, "        {name} = {default},");
            let copy = if ty == Ty::Vector {
                format!("{{ properties.{name}[1], properties.{name}[2], properties.{name}[3] }}")
            } else {
                format!("properties.{name}")
            };
            let _ = writeln!(state, "        vars.{name} = {copy}");
            compiler.vars.push((name, ty));
        }
        compiler.functions = self.function_signatures()?;
        let functions = compiler.compile_functions(&self.functions)?;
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
        // Listeners register first in on_start, so a start action can emit to them.
        let mut listeners = String::new();
        for (index, event) in self.events.iter().enumerate() {
            let path = format!("events[{index}]");
            let on = event.spec.name;
            if event_spec(on) != Some(event.spec) {
                return Err(at(&format!("{path}.on"), format!("unknown event {on:?}")));
            }
            event.check(&path, "on")?;
            let actions = event.actions("actions").unwrap_or_default();
            let waits = waits(actions, &compiler.functions);
            let mut body = String::new();
            let _ = writeln!(body, "        -- {path}: on {on}");
            let (part, indent, scope) = match on {
                "event" => {
                    let event = name(&format!("{path}.name"), event.name("name"))?;
                    let _ = writeln!(
                        body,
                        "        host.on({}, function(payload, host)",
                        lua_string(event)
                    );
                    (Part::Listeners, 3, Scope::new(false, 3))
                }
                "button_pressed" | "button_released" | "button_triggered" => {
                    // Read from the tick's input in on_update, the same
                    // recorded input Lua's host.button sees.
                    let action = name(&format!("{path}.action"), event.name("action"))?;
                    let part = on.trim_start_matches("button_");
                    let _ = writeln!(
                        body,
                        "        if host.button({}).{part} then",
                        lua_string(action)
                    );
                    let slot = CALLBACKS
                        .iter()
                        .position(|(event, _, _)| *event == "update")
                        .expect("update callback");
                    (Part::Callback(slot), 3, Scope::new(false, 3))
                }
                "game_variable_changed" => {
                    // Polled in on_update like the button events; the game
                    // checks the name when the script runs.
                    let game = game_name(&format!("{path}.game"), event.name("game"))?;
                    let _ = writeln!(
                        body,
                        "        if host.vars.changed({}) then",
                        lua_string(&game)
                    );
                    let slot = CALLBACKS
                        .iter()
                        .position(|(event, _, _)| *event == "update")
                        .expect("update callback");
                    (Part::Callback(slot), 3, Scope::new(false, 3))
                }
                _ => {
                    let slot = CALLBACKS
                        .iter()
                        .position(|(event, _, _)| *event == on)
                        .expect("every event but `event` has a callback");
                    let other = matches!(on, "trigger_enter" | "trigger_exit" | "collision_enter");
                    if on == "animation_event" {
                        let marker = name(&format!("{path}.name"), event.name("name"))?;
                        let _ =
                            writeln!(body, "        if event_name == {} then", lua_string(marker));
                        (Part::Callback(slot), 3, Scope::new(other, 3))
                    } else {
                        (Part::Callback(slot), 2, Scope::new(other, 2))
                    }
                }
            };
            let mut scope = scope;
            if waits {
                let _ = writeln!(body, "{}host.start_coroutine(function()", pad(indent));
                scope.indent = indent + 1;
            }
            if loops(actions, &compiler.functions) {
                let _ = writeln!(body, "{}local steps = 0", pad(scope.indent));
                scope.counted = true;
            }
            compiler.event = format!("On {}", event.spec.title);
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
            let target = match part {
                Part::Callback(slot) => &mut bodies[slot],
                _ => &mut listeners,
            };
            compiler.marks.moved(Part::Event, part, target.len());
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
             ",
        );
        if compiler.warns.get() {
            out.push_str(WARN_ONCE);
        }
        if compiler.calculates.get() {
            out.push_str(calc::LUA_HELPERS);
        }
        if compiler.games.get() {
            out.push_str(GAME_HELPER);
        }
        if compiler.properties.get() {
            out.push_str(property::LUA_HELPERS);
        }
        if compiler.assigns.get() {
            out.push_str(property::ASSIGN_HELPER);
        }
        if compiler.wholes.get() {
            out.push_str(property::WHOLE_HELPER);
        }
        if compiler.calls.get() {
            out.push_str(call::CALL_HELPER);
        }
        if compiler.results.get() {
            out.push_str(call::RESULT_HELPER);
        }
        compiler
            .marks
            .moved(Part::Functions, Part::Whole, out.len());
        out.push_str(&functions);
        out.push_str(
            "local function state(properties)\n    if vars == nil then\n        vars = {}\n",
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
            let callback = Part::Callback(start);
            compiler.marks.moved(callback, callback, listeners.len());
            compiler.marks.moved(Part::Listeners, callback, 0);
            bodies[start] = listeners + &bodies[start];
        }
        for (slot, ((_, callback, parameters), body)) in CALLBACKS.iter().zip(&bodies).enumerate() {
            if body.is_empty() && !(*callback == "on_start" && bodies.iter().all(String::is_empty))
            {
                continue;
            }
            let _ = writeln!(out, "    {callback} = function({parameters})");
            out.push_str("        local v = state(properties)\n");
            compiler
                .marks
                .moved(Part::Callback(slot), Part::Whole, out.len());
            out.push_str(body);
            out.push_str("    end,\n");
        }
        out.push_str("}\n");
        if out.len() > MAX_LUA_SOURCE_BYTES {
            return Err(error(format!(
                "the generated Lua is over {MAX_LUA_SOURCE_BYTES} bytes (MAX_LUA_SOURCE_BYTES)"
            )));
        }
        let lines = compiler.marks.lines(&out);
        Ok((out, lines))
    }
}

fn pad(indent: usize) -> String {
    "    ".repeat(indent)
}

fn default(path: &str, value: &VariableValue) -> Result<(String, Ty)> {
    Ok(match value {
        VariableValue::Number(value) => (number(*value), Ty::Number),
        VariableValue::Bool(flag) => (flag.to_string(), Ty::Bool),
        VariableValue::Text(text)
            if matches!(text.as_str(), "object" | "asset" | "prefab" | "sound") =>
        {
            return Err(at(
                path,
                format!("the text {text:?} is reserved; declare a reference with \"type\""),
            ))
        }
        VariableValue::Text(text) => (lua_string(text), Ty::Text),
        VariableValue::Vector(values) => (
            format!(
                "{{ {}, {}, {} }}",
                number(values[0]),
                number(values[1]),
                number(values[2])
            ),
            Ty::Vector,
        ),
        VariableValue::Object => ("\"object\"".into(), Ty::Object),
        VariableValue::Sound => ("\"sound\"".into(), Ty::Sound),
        VariableValue::Prefab => ("\"prefab\"".into(), Ty::Prefab),
    })
}

/// Lua for a warning shown once per object and place.
const WARN_ONCE: &str = "\
local warned = {}
local function warn_once(host, at, message)
    if not warned[at] then
        warned[at] = true
        host.warn(message)
    end
end
";

/// Lua that reads a Game Variable and checks the type the script expects,
/// so a variable whose type changed in Project Settings stops the script
/// with an error naming it.
const GAME_HELPER: &str = "\
local game_types = { number = \"a number\", boolean = \"a Boolean\", string = \"text\" }
local function game(host, name, kind)
    local value = host.vars.get(name)
    if type(value) ~= kind then
        error(\"Game Variable \\\"\" .. name .. \"\\\" is \" .. game_types[type(value)] .. \", not \" .. game_types[kind], 2)
    end
    return value
end
";

/// A Game Variable name: the variable name rule. Whether the project has
/// it is checked when the script runs.
fn game_name(path: &str, name: Option<&str>) -> Result<String> {
    let name = name.ok_or_else(|| at(path, "expected a Game Variable name in quotes"))?;
    variable_name(path, name)
}

/// Whether any action in the list, or inside one, is a loop or runs a
/// function that loops.
fn loops(actions: &[Node], functions: &[FunctionInfo]) -> bool {
    finds(
        actions,
        functions,
        &|name| matches!(name, "repeat" | "while"),
        &|function| function.loops,
    )
}

/// Whether any action in the list, or inside one, waits or runs a function
/// that waits.
fn waits(actions: &[Node], functions: &[FunctionInfo]) -> bool {
    finds(actions, functions, &|name| name == "wait", &|function| {
        function.waits
    })
}

fn finds(
    actions: &[Node],
    functions: &[FunctionInfo],
    action: &dyn Fn(&str) -> bool,
    function: &dyn Fn(&FunctionInfo) -> bool,
) -> bool {
    actions.iter().any(|node| {
        action(node.spec.name)
            || (node.spec.name == "run_function"
                && functions
                    .iter()
                    .find(|info| Some(info.name.as_str()) == node.name("function"))
                    .is_some_and(function))
            || node.args.iter().flatten().any(|arg| {
                matches!(arg, Arg::Actions(children) if finds(children, functions, action, function))
            })
    })
}

/// Every `run_function` in the list or inside one: the function it names
/// and the action's path.
fn calls<'a>(actions: &'a [Node], path: &str, out: &mut Vec<(&'a str, String)>) {
    for (index, node) in actions.iter().enumerate() {
        let here = format!("{path}[{index}]");
        if node.spec.name == "run_function" {
            if let Some(name) = node.name("function") {
                out.push((name, here.clone()));
            }
        }
        for (field, arg) in node.spec.fields.iter().zip(&node.args) {
            if let Some(Arg::Actions(children)) = arg {
                calls(children, &format!("{here}.{}", field.key), out);
            }
        }
    }
}

impl VisualScript {
    /// Each function's name and inputs, checked, then whether each waits
    /// and loops. A function that runs itself, directly or through
    /// another, is refused at the call that closes the cycle.
    fn function_signatures(&self) -> Result<Vec<FunctionInfo>> {
        if self.functions.len() > MAX_FUNCTIONS {
            return Err(at(
                &format!("functions[{MAX_FUNCTIONS}]"),
                format!("a file has at most {MAX_FUNCTIONS} functions"),
            ));
        }
        let mut infos: Vec<FunctionInfo> = Vec::with_capacity(self.functions.len());
        for (index, function) in self.functions.iter().enumerate() {
            let path = format!("functions[{index}]");
            let name = variable_name(&format!("{path}.name"), &function.name)?;
            if infos.iter().any(|info| info.name == name) {
                return Err(at(
                    &format!("{path}.name"),
                    format!("{name:?} is declared twice"),
                ));
            }
            if function.inputs.len() > MAX_INPUTS {
                return Err(at(
                    &format!("{path}.inputs[{MAX_INPUTS}]"),
                    format!("a function has at most {MAX_INPUTS} inputs"),
                ));
            }
            let mut inputs: Vec<(String, Ty)> = Vec::with_capacity(function.inputs.len());
            for (number, input) in function.inputs.iter().enumerate() {
                let path = format!("{path}.inputs[{number}]");
                let input_name = variable_name(&format!("{path}.name"), &input.name)?;
                if inputs.iter().any(|(known, _)| *known == input_name) {
                    return Err(at(
                        &format!("{path}.name"),
                        format!("{input_name:?} is declared twice"),
                    ));
                }
                if !VariableType::INPUTS.contains(&input.ty) {
                    return Err(at(
                        &format!("{path}.type"),
                        "an input is a number, Boolean, text or vector",
                    ));
                }
                inputs.push((input_name, input.ty.into()));
            }
            infos.push(FunctionInfo {
                name,
                inputs,
                waits: false,
                loops: false,
            });
        }
        self.refuse_cycles()?;
        // Without cycles, each pass settles at least one more level of calls.
        for _ in 0..=self.functions.len() {
            let mut changed = false;
            for (index, function) in self.functions.iter().enumerate() {
                let waits = waits(&function.actions, &infos);
                let loops = loops(&function.actions, &infos);
                let info = &mut infos[index];
                changed |= info.waits != waits || info.loops != loops;
                info.waits = waits;
                info.loops = loops;
            }
            if !changed {
                break;
            }
        }
        Ok(infos)
    }

    fn refuse_cycles(&self) -> Result<()> {
        let edges: Vec<Vec<(usize, String)>> = self
            .functions
            .iter()
            .enumerate()
            .map(|(index, function)| {
                let mut found = Vec::new();
                calls(
                    &function.actions,
                    &format!("functions[{index}].actions"),
                    &mut found,
                );
                found
                    .into_iter()
                    .filter_map(|(name, path)| {
                        self.functions
                            .iter()
                            .position(|function| function.name == name)
                            .map(|callee| (callee, path))
                    })
                    .collect()
            })
            .collect();
        // 0: not seen, 1: on the current chain, 2: done.
        let mut state = vec![0u8; self.functions.len()];
        let mut chain = Vec::new();
        fn visit(
            node: usize,
            script: &VisualScript,
            edges: &[Vec<(usize, String)>],
            state: &mut [u8],
            chain: &mut Vec<usize>,
        ) -> Result<()> {
            state[node] = 1;
            chain.push(node);
            for (callee, path) in &edges[node] {
                match state[*callee] {
                    1 => {
                        let start = chain.iter().position(|known| known == callee).unwrap_or(0);
                        let names = chain[start..]
                            .iter()
                            .chain(std::iter::once(callee))
                            .map(|index| script.functions[*index].name.as_str())
                            .collect::<Vec<_>>()
                            .join(" › ");
                        return Err(at(
                            &format!("{path}.function"),
                            format!(
                                "runs {:?} again ({names}); a function cannot run itself, directly or through another",
                                script.functions[*callee].name
                            ),
                        ));
                    }
                    0 => visit(*callee, script, edges, state, chain)?,
                    _ => {}
                }
            }
            chain.pop();
            state[node] = 2;
            Ok(())
        }
        for node in 0..self.functions.len() {
            if state[node] == 0 {
                visit(node, self, &edges, &mut state, &mut chain)?;
            }
        }
        Ok(())
    }
}

fn expr<'a>(path: &str, arg: Option<&'a Arg>) -> Result<&'a Expr> {
    match arg {
        Some(Arg::Value(expr)) => Ok(expr),
        _ => Err(at(path, "expected a value")),
    }
}

impl Compiler {
    /// Each function once, as `fns.name = function(host, v, steps, in_a)`.
    /// A run passes the event's loop step count and gets it back, so the
    /// event and the functions it runs share one limit.
    fn compile_functions(&mut self, functions: &[Function]) -> Result<String> {
        if functions.is_empty() {
            return Ok(String::new());
        }
        let mut out = String::from("local fns = {}\n");
        for (index, function) in functions.iter().enumerate() {
            let path = format!("functions[{index}]");
            let inputs = self.functions[index].inputs.clone();
            let name = self.functions[index].name.clone();
            let mut parameters = String::from("host, v, steps");
            for (input, _) in &inputs {
                let _ = write!(parameters, ", in_{input}");
            }
            let _ = writeln!(out, "-- {path}: {name}");
            let _ = writeln!(out, "fns.{name} = function({parameters})");
            self.event = format!("Function {name}");
            self.inputs = Some(inputs);
            let scope = Scope {
                counted: true,
                ..Scope::new(false, 1)
            };
            for (number, action) in function.actions.iter().enumerate() {
                let action_path = format!("{path}.actions[{number}]");
                let _ = writeln!(out, "    -- {action_path}");
                self.action(&mut out, &action_path, action, scope, 0)?;
            }
            out.push_str("    return steps\nend\n");
        }
        self.inputs = None;
        self.marks.moved(Part::Event, Part::Functions, 0);
        Ok(out)
    }

    /// A `run_function` action: one value of the right type per input.
    fn run_function(
        &self,
        out: &mut String,
        path: &str,
        node: &Node,
        scope: Scope,
        depth: usize,
    ) -> Result<()> {
        let function_path = format!("{path}.function");
        let name = name(&function_path, node.name("function"))?;
        let Some(function) = self.functions.iter().find(|info| info.name == name) else {
            return Err(at(
                &function_path,
                format!("no function named {name:?}; add it under functions"),
            ));
        };
        let given: &[InputValue] = match node.arg("inputs") {
            Some(Arg::Inputs(given)) => given,
            _ => &[],
        };
        for (index, input) in given.iter().enumerate() {
            let input_path = format!("{path}.inputs[{index}].name");
            if given[..index].iter().any(|known| known.name == input.name) {
                return Err(at(&input_path, format!("{:?} is given twice", input.name)));
            }
            if !function
                .inputs
                .iter()
                .any(|(known, _)| *known == input.name)
            {
                let expected = if function.inputs.is_empty() {
                    "it has no inputs".to_owned()
                } else {
                    format!(
                        "expected {}",
                        function
                            .inputs
                            .iter()
                            .map(|(known, _)| known.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                };
                return Err(at(
                    &input_path,
                    format!("{name:?} has no input {:?}; {expected}", input.name),
                ));
            }
        }
        let steps = if scope.counted { "steps" } else { "0" };
        let mut arguments = format!("host, v, {steps}");
        for (input, ty) in &function.inputs {
            let Some(index) = given.iter().position(|known| known.name == *input) else {
                return Err(at(
                    &format!("{path}.inputs"),
                    format!("needs a value for the input {input:?}"),
                ));
            };
            let code = self.expect(
                &format!("{path}.inputs[{index}].value"),
                &given[index].value,
                *ty,
                depth,
            )?;
            let _ = write!(arguments, ", {code}");
        }
        let i = pad(scope.indent);
        if scope.counted {
            let _ = writeln!(out, "{i}steps = fns.{name}({arguments})");
        } else {
            let _ = writeln!(out, "{i}fns.{name}({arguments})");
        }
        Ok(())
    }

    fn var(&self, path: &str, name: Option<&str>) -> Result<(String, Ty)> {
        let name = name.ok_or_else(|| at(path, "expected a variable name in quotes"))?;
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

    fn value(&self, path: &str, value: &Expr, depth: usize) -> Result<(String, Ty)> {
        if depth > MAX_DEPTH {
            return Err(at(path, "nested too deeply"));
        }
        Ok(match value {
            Expr::Number(value) => (number(*value), Ty::Number),
            Expr::Bool(flag) => (flag.to_string(), Ty::Bool),
            Expr::Text(text) => (lua_string(text), Ty::Text),
            Expr::Vector(items) => {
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
            Expr::Var(var) => {
                let (name, ty) = self.var(&format!("{path}.var"), Some(var))?;
                (format!("v.{name}"), ty)
            }
            Expr::Game(game, ty) => {
                let name = game_name(&format!("{path}.game"), Some(game))?;
                let (kind, ty) = match ty {
                    VariableType::Number => ("number", Ty::Number),
                    VariableType::Boolean => ("boolean", Ty::Bool),
                    VariableType::Text => ("string", Ty::Text),
                    _ => {
                        return Err(at(
                            &format!("{path}.type"),
                            "expected \"number\", \"boolean\" or \"text\"",
                        ))
                    }
                };
                self.games.set(true);
                (format!("game(host, {}, \"{kind}\")", lua_string(&name)), ty)
            }
            Expr::Property(read) => self.read_property(path, read)?,
            Expr::Input(input) => {
                let Some(inputs) = &self.inputs else {
                    return Err(at(path, "an input exists only inside its function"));
                };
                let Some((known, ty)) = inputs.iter().find(|(known, _)| known == input) else {
                    return Err(at(
                        &format!("{path}.input"),
                        format!("this function has no input {input:?}"),
                    ));
                };
                (format!("in_{known}"), *ty)
            }
            Expr::Get(Get::TickLength) => ("host.dt()".into(), Ty::Number),
            Expr::Get(Get::Time) => ("host.time()".into(), Ty::Number),
            Expr::Get(Get::Axis(action)) => {
                let action = name(&format!("{path}.name"), Some(action))?;
                (format!("host.axis({})", lua_string(action)), Ty::Number)
            }
            Expr::Get(Get::Button(action)) => {
                let action = name(&format!("{path}.name"), Some(action))?;
                (
                    format!("host.button({}).held", lua_string(action)),
                    Ty::Bool,
                )
            }
            Expr::Get(Get::Index) => match self.repeats.get() {
                0 => return Err(at(path, "Index exists only inside Repeat actions")),
                repeats => (format!("index{repeats}"), Ty::Number),
            },
            Expr::Calc(calc) => {
                let level = self.calcs.get();
                if level >= MAX_CALC_DEPTH {
                    return Err(at(
                        path,
                        format!(
                            "calculations are inside one another more than {MAX_CALC_DEPTH} deep"
                        ),
                    ));
                }
                self.calcs.set(level + 1);
                let result = self.calc(path, calc, depth);
                self.calcs.set(level);
                result?
            }
        })
    }

    /// A calculation's Lua and type. Each operand must be the number or
    /// vector the operation takes there.
    fn calc(&self, path: &str, calc: &Calc, depth: usize) -> Result<(String, Ty)> {
        let op = calc.op;
        if calc.args.len() != op.arity() {
            return Err(at(
                &format!("{path}.args"),
                format!("{:?} takes {} values", op.name(), op.arity()),
            ));
        }
        let shape_ty = |shape| match shape {
            Shape::Number => Ty::Number,
            Shape::Vector => Ty::Vector,
        };
        let mut codes = Vec::with_capacity(calc.args.len());
        let mut first = Shape::Number;
        for (index, arg) in calc.args.iter().enumerate() {
            let arg_path = format!("{path}.args[{index}]");
            let (code, ty) = self.value(&arg_path, arg, depth + 1)?;
            let shape = match ty {
                Ty::Number => Shape::Number,
                Ty::Vector => Shape::Vector,
                other => {
                    return Err(at(
                        &arg_path,
                        format!(
                            "expected a number or an [x, y, z] vector, found {}",
                            other.name()
                        ),
                    ))
                }
            };
            if index == 0 {
                first = shape;
            }
            let wanted = op.operands(first).0[index];
            if wanted != shape {
                return Err(at(
                    &arg_path,
                    format!(
                        "{} takes {} here, found {}",
                        op.title(),
                        shape_ty(wanted).name(),
                        ty.name()
                    ),
                ));
            }
            codes.push(code);
        }
        let result = op.operands(first).1;
        self.warns.set(true);
        self.calculates.set(true);
        let place = format!("{} › {} ({path})", self.event, self.action.get());
        Ok((
            op.lua(&codes, result, &lua_string(&place)),
            shape_ty(result),
        ))
    }

    fn expect(&self, path: &str, value: &Expr, ty: Ty, depth: usize) -> Result<String> {
        let (code, found) = self.value(path, value, depth)?;
        if found != ty {
            return Err(at(
                path,
                format!("expected {}, found {}", ty.name(), found.name()),
            ));
        }
        Ok(code)
    }

    fn condition(&self, path: &str, condition: &Condition) -> Result<String> {
        let (left, op, right) = match condition {
            Condition::Value(value) => return self.expect(path, value, Ty::Bool, 0),
            Condition::Compare { left, op, right } => (left, op.lua(), right),
        };
        let (left, left_ty) = self.value(&format!("{path}.left"), left, 0)?;
        let (right, right_ty) = self.value(&format!("{path}.right"), right, 0)?;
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

    fn target(&self, path: &str, node: &Node, scope: Scope) -> Result<Option<String>> {
        self.target_code(
            &format!("{path}.target"),
            node.name("target"),
            (scope.other, scope.current),
        )
    }

    /// The Lua for a `target` key at `path`, `None` for the script's own
    /// object. `scope` says whether `other` and `$current` exist there.
    fn target_code(
        &self,
        path: &str,
        target: Option<&str>,
        (other, current): (bool, bool),
    ) -> Result<Option<String>> {
        Ok(match target {
            None | Some("self") => None,
            Some("other") => {
                if !other {
                    return Err(at(
                        path,
                        "\"other\" exists only in trigger and collision events",
                    ));
                }
                Some("other".into())
            }
            Some(CURRENT_OBJECT_TARGET) => {
                if !current {
                    return Err(at(
                        path,
                        "Current Object exists only inside For Each Tagged Object actions",
                    ));
                }
                // The handle's id becomes nil once its object leaves Play.
                // Check on each use because this coroutine may have waited.
                Some("(current.id and current)".into())
            }
            Some(value) => {
                let (name, ty) = self.var(path, Some(value))?;
                if ty != Ty::Object {
                    return Err(at(
                        path,
                        format!("{name:?} is {}, not an object variable", ty.name()),
                    ));
                }
                Some(format!("v.{name}"))
            }
        })
    }

    /// The list's row for a node's or value's `component` and `field`.
    fn property_row(
        &self,
        path: &str,
        component: Option<&str>,
        field: Option<&str>,
    ) -> Result<&'static RuntimeField> {
        let component_path = format!("{path}.component");
        let component = name(&component_path, component)?;
        let components = field_components();
        let Some((_, title)) = components.iter().find(|(known, _)| *known == component) else {
            return Err(at(
                &component_path,
                format!(
                    "no properties of a component {component:?}; expected one of {}",
                    components
                        .iter()
                        .map(|(known, _)| *known)
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            ));
        };
        let field_path = format!("{path}.field");
        let field = name(&field_path, field)?;
        runtime_field(component, field).ok_or_else(|| {
            at(
                &field_path,
                format!(
                    "{title} has no property {field:?}; expected one of {}",
                    fields_of(component)
                        .map(|row| row.field)
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            )
        })
    }

    /// A Component Property value: its row's value, or the type's default
    /// with one warning when the target lacks the component.
    fn read_property(&self, path: &str, read: &PropertyRead) -> Result<(String, Ty)> {
        let row = self.property_row(path, Some(&read.component), Some(&read.field))?;
        let target = self.target_code(
            &format!("{path}.target"),
            read.target.as_deref(),
            self.scope.get(),
        )?;
        let handle = target.unwrap_or_else(|| "host.self".into());
        let (fallback, ty) = match row.ty() {
            VariableType::Number => ("0", Ty::Number),
            VariableType::Boolean => ("false", Ty::Bool),
            VariableType::Text => ("\"\"", Ty::Text),
            _ => ("{ 0, 0, 0 }", Ty::Vector),
        };
        self.warns.set(true);
        self.properties.set(true);
        let place = format!("{} › {} ({path})", self.event, self.action.get());
        Ok((
            format!(
                "property(host, {handle}, {}, {}, {fallback}, {})",
                lua_string(row.lua_kind),
                lua_string(row.read),
                lua_string(&place)
            ),
            ty,
        ))
    }

    fn action(
        &self,
        out: &mut String,
        path: &str,
        node: &Node,
        scope: Scope,
        depth: usize,
    ) -> Result<()> {
        let outer = self.scope.replace((scope.other, scope.current));
        let mark = self.marks.open(path, out.len());
        let result = self.action_body(out, path, node, scope, depth);
        self.marks.close(mark, out.len());
        self.scope.set(outer);
        result
    }

    fn action_body(
        &self,
        out: &mut String,
        path: &str,
        node: &Node,
        scope: Scope,
        depth: usize,
    ) -> Result<()> {
        if depth > MAX_DEPTH {
            return Err(at(path, "nested too deeply"));
        }
        let what = node.spec.name;
        if action_spec(what) != Some(node.spec) {
            return Err(at(
                &format!("{path}.do"),
                format!("unknown action {what:?}"),
            ));
        }
        node.check(path, "do")?;
        self.action.set(node.spec.title);
        let i = pad(scope.indent);
        let field = |key: &str| format!("{path}.{key}");
        let value = |key: &str| expr(&field(key), node.arg(key));
        let target = self.target(path, node, scope)?;
        let handle = target.clone().unwrap_or_else(|| "host.self".into());
        match what {
            "move" | "rotate" | "set_position" | "set_scale" => {
                let key = if matches!(what, "move" | "rotate") {
                    "by"
                } else {
                    "value"
                };
                let vector = self.expect(&field(key), value(key)?, Ty::Vector, depth)?;
                let step = match node.arg("per_second") {
                    None | Some(Arg::Value(Expr::Bool(true))) => " * host.dt()".to_owned(),
                    Some(Arg::Value(Expr::Bool(false))) => String::new(),
                    Some(per_second) => {
                        let path = field("per_second");
                        let flag =
                            self.expect(&path, expr(&path, Some(per_second))?, Ty::Bool, depth)?;
                        format!(" * ({flag} and host.dt() or 1)")
                    }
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
                let value = self.expect(&field("value"), value("value")?, Ty::Bool, depth)?;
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
                let (prefab, ty) = self.var(&field("prefab"), node.name("prefab"))?;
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
                if node.arg("position").is_some() {
                    let position =
                        self.expect(&field("position"), value("position")?, Ty::Vector, depth)?;
                    let _ = writeln!(out, "{i}        local p = {position}");
                    let _ = writeln!(out, "{i}        pose.translation = {{ p[1], p[2], p[3] }}");
                }
                let _ = writeln!(out, "{i}        host.spawn(v.{prefab}, pose)");
                let _ = writeln!(out, "{i}    end");
                let _ = writeln!(out, "{i}end");
            }
            "play_sound" => {
                let (sound, ty) = self.var(&field("sound"), node.name("sound"))?;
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
                let scene = self.expect(&field("scene"), value("scene")?, Ty::Text, depth)?;
                let _ = writeln!(out, "{i}host.load_scene({scene})");
            }
            "log" => {
                let (message, _) = self.value(&field("message"), value("message")?, depth)?;
                let _ = writeln!(out, "{i}host.log(text({message}))");
            }
            "wait" => {
                let seconds =
                    self.expect(&field("seconds"), value("seconds")?, Ty::Number, depth)?;
                let _ = writeln!(out, "{i}host.wait({seconds})");
                if scope.counted {
                    let _ = writeln!(out, "{i}steps = 0");
                }
            }
            "set" | "add" => {
                let (name, ty) = self.var(&field("var"), node.name("var"))?;
                if what == "add" && !matches!(ty, Ty::Number | Ty::Vector) {
                    return Err(at(
                        &field("var"),
                        format!("{name:?} is {}; add needs a number or vector", ty.name()),
                    ));
                }
                let value = self.expect(&field("value"), value("value")?, ty, depth)?;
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
            "set_game_variable" => {
                let game = game_name(&field("game"), node.name("game"))?;
                let (value, ty) = self.value(&field("value"), value("value")?, depth)?;
                if !matches!(ty, Ty::Number | Ty::Bool | Ty::Text) {
                    return Err(at(
                        &field("value"),
                        format!(
                            "a Game Variable holds a number, a Boolean or text, found {}",
                            ty.name()
                        ),
                    ));
                }
                let _ = writeln!(out, "{i}host.vars.set({}, {value})", lua_string(&game));
            }
            "add_game_variable" => {
                let game = game_name(&field("game"), node.name("game"))?;
                let value = self.expect(&field("value"), value("value")?, Ty::Number, depth)?;
                self.games.set(true);
                let game = lua_string(&game);
                let _ = writeln!(
                    out,
                    "{i}host.vars.set({game}, game(host, {game}, \"number\") + {value})"
                );
            }
            "set_component_property" => {
                let row = self.property_row(path, node.name("component"), node.name("field"))?;
                let value_path = field("value");
                let expr = value("value")?;
                let hold = |code: &str| match row.range {
                    Some((low, high)) => format!("hold({code}, {}, {})", number(low), number(high)),
                    None => code.to_owned(),
                };
                let _ = writeln!(out, "{i}do");
                let value = match row.kind {
                    ValueKind::Text => {
                        let (code, _) = self.value(&value_path, expr, depth)?;
                        format!("text({code})")
                    }
                    ValueKind::Number => {
                        hold(&self.expect(&value_path, expr, Ty::Number, depth)?)
                    }
                    ValueKind::Whole => {
                        self.wholes.set(true);
                        let code = self.expect(&value_path, expr, Ty::Number, depth)?;
                        format!("whole({})", hold(&code))
                    }
                    ValueKind::Toggle => self.expect(&value_path, expr, Ty::Bool, depth)?,
                    ValueKind::Color => {
                        let code = self.expect(&value_path, expr, Ty::Vector, depth)?;
                        let _ = writeln!(out, "{i}    local d = {code}");
                        format!("{{ {}, {}, {} }}", hold("d[1]"), hold("d[2]"), hold("d[3]"))
                    }
                };
                self.warns.set(true);
                self.properties.set(true);
                let place = format!("{} › {} ({path})", self.event, node.spec.title);
                let (helper, key) = match row.write {
                    Setter::Method(method) => ("set_property", method),
                    Setter::Assign => {
                        self.assigns.set(true);
                        ("set_field", row.read)
                    }
                };
                let _ = writeln!(
                    out,
                    "{i}    {helper}(host, {handle}, {}, {}, {value}, {})",
                    lua_string(row.lua_kind),
                    lua_string(key),
                    lua_string(&place)
                );
                let _ = writeln!(out, "{i}end");
            }
            "emit" => {
                let event = name(&field("event"), node.name("event"))?;
                match node.arg("payload") {
                    Some(_) => {
                        let (payload, _) =
                            self.value(&field("payload"), value("payload")?, depth)?;
                        let _ = writeln!(out, "{i}host.emit({}, {payload})", lua_string(event));
                    }
                    None => {
                        let _ = writeln!(out, "{i}host.emit({})", lua_string(event));
                    }
                }
            }
            "if" => {
                let condition = match node.arg("condition") {
                    Some(Arg::Condition(condition)) => {
                        self.condition(&field("condition"), condition)?
                    }
                    _ => return Err(at(&field("condition"), "expected a condition")),
                };
                let _ = writeln!(out, "{i}if {condition} then");
                let inner = Scope {
                    indent: scope.indent + 1,
                    ..scope
                };
                for (index, action) in node.actions("then").unwrap_or_default().iter().enumerate() {
                    self.action(
                        out,
                        &format!("{path}.then[{index}]"),
                        action,
                        inner,
                        depth + 1,
                    )?;
                }
                let otherwise = node.actions("else").unwrap_or_default();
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
                let _ = writeln!(out, "{i}end");
            }
            "for_each_tagged" => {
                let tag = self.expect(&field("tag"), value("tag")?, Ty::Text, depth)?;
                let _ = writeln!(
                    out,
                    "{i}for _, current in ipairs(host.find_all_with_tag({tag})) do"
                );
                let inner = Scope {
                    current: true,
                    indent: scope.indent + 1,
                    ..scope
                };
                for (index, action) in node
                    .actions("actions")
                    .unwrap_or_default()
                    .iter()
                    .enumerate()
                {
                    let child = format!("{path}.actions[{index}]");
                    let _ = writeln!(out, "{}-- {child}", pad(inner.indent));
                    self.action(out, &child, action, inner, depth + 1)?;
                }
                let _ = writeln!(out, "{i}end");
            }
            "repeat" | "while" => {
                if scope.loops >= MAX_LOOP_DEPTH {
                    return Err(at(
                        path,
                        format!("loops are inside one another more than {MAX_LOOP_DEPTH} deep"),
                    ));
                }
                let repeats = self.repeats.get();
                if what == "repeat" {
                    let times = self.expect(&field("times"), value("times")?, Ty::Number, depth)?;
                    let _ = writeln!(out, "{i}for index{} = 1, {times} do", repeats + 1);
                } else {
                    let condition = match node.arg("condition") {
                        Some(Arg::Condition(condition)) => {
                            self.condition(&field("condition"), condition)?
                        }
                        _ => return Err(at(&field("condition"), "expected a condition")),
                    };
                    let _ = writeln!(out, "{i}while {condition} do");
                }
                self.warns.set(true);
                let place = format!("{} › {} ({path})", self.event, node.spec.title);
                let message =
                    format!("{place}: stopped after {MAX_LOOP_STEPS} loop steps in one tick");
                let _ = writeln!(out, "{i}    if steps >= {MAX_LOOP_STEPS} then");
                let warn = format!(
                    "warn_once(host, {}, {})",
                    lua_string(path),
                    lua_string(&message)
                );
                if self.functions.is_empty() {
                    let _ = writeln!(out, "{i}        {warn}");
                } else {
                    // Only the first loop to reach the limit warns, so a
                    // loop that runs a looping function stops quietly.
                    let _ = writeln!(out, "{i}        if steps == {MAX_LOOP_STEPS} then");
                    let _ = writeln!(out, "{i}            {warn}");
                    let _ = writeln!(out, "{i}            steps = {}", MAX_LOOP_STEPS + 1);
                    let _ = writeln!(out, "{i}        end");
                }
                let _ = writeln!(out, "{i}        break");
                let _ = writeln!(out, "{i}    end");
                let _ = writeln!(out, "{i}    steps = steps + 1");
                let inner = Scope {
                    indent: scope.indent + 1,
                    loops: scope.loops + 1,
                    ..scope
                };
                if what == "repeat" {
                    self.repeats.set(repeats + 1);
                }
                let result = node
                    .actions("actions")
                    .unwrap_or_default()
                    .iter()
                    .enumerate()
                    .try_for_each(|(index, action)| {
                        let child = format!("{path}.actions[{index}]");
                        let _ = writeln!(out, "{}-- {child}", pad(inner.indent));
                        self.action(out, &child, action, inner, depth + 1)
                    });
                self.repeats.set(repeats);
                result?;
                let _ = writeln!(out, "{i}end");
            }
            "run_function" => self.run_function(out, path, node, scope, depth)?,
            "call_script_function" => {
                self.call_script_function(out, path, node, scope, &handle, depth)?
            }
            _ => unreachable!("every action in ACTIONS is compiled"),
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "visual_script_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "visual_script_lines_tests.rs"]
mod lines_tests;

#[cfg(test)]
#[path = "visual_script_call_tests.rs"]
mod call_tests;

#[cfg(test)]
#[path = "visual_script_property_tests.rs"]
mod property_tests;

#[cfg(test)]
#[path = "visual_script_function_tests.rs"]
mod function_tests;
