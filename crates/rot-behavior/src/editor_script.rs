//! Editor scripts: project Lua files in `Editor/` that edit the open scene
//! when the creator runs them from the Tools menu. They use the gameplay
//! sandbox (no `io`, `os`, `load`, `require` or `debug`), plus `print` and an
//! `editor` table that reaches the scene only through an allowlist of the
//! operations AI apps use, and the project's Assets folder only through
//! `editor.write_asset` and `editor.read_asset`, whose paths and sizes the
//! editor checks. Game scripts never get this table. The instruction budget
//! is the only stop, because a script runs on the editor's UI thread.
use std::cell::{Cell, RefCell};

use mlua::{Function, MultiValue, Value};
use rot_scene::PropertyValue;
use serde_json::Value as Json;

pub use crate::editor_script_shortcut::EditorScriptShortcut;
use crate::lua_json::{to_json, to_lua, JsonLimits};
use crate::script_properties::{declared, ordered, PropertyHints};
use crate::{DiagnosticCode, Engine, Limits, Phase};

/// Scene operations an editor script may call. Anything that saves,
/// imports, builds, plays or undoes is absent and refused by name. Text
/// files go through `editor.write_asset` instead.
pub const EDITOR_SCRIPT_OPERATIONS: [&str; 16] = [
    "scene_inspect",
    "scene_components_inspect",
    "asset_inspect",
    "scene_create",
    "scene_group_create",
    "scene_duplicate",
    "scene_transform",
    "scene_transform_many",
    "scene_rename",
    "scene_reparent",
    "scene_delete",
    "scene_delete_many",
    "scene_components_edit",
    "scene_mesh",
    "scene_model_place",
    // Only `action = "save"` and `"apply"`; the editor refuses the rest.
    "scene_prefab",
];

const INSTRUCTIONS: u64 = 10_000_000;
const MEMORY_BYTES: usize = 64 * 1024 * 1024;
const MAX_CALLS: usize = 1_024;
const MAX_NAME_CHARS: usize = 80;
const MAX_PRINT_LINES: usize = 1_000;
const MAX_PRINT_BYTES: usize = 4_096;
/// Most lines in a panel run's report.
pub const MAX_EDITOR_SCRIPT_REPORT_LINES: usize = 500;
const MAX_REPORT_LINES: usize = MAX_EDITOR_SCRIPT_REPORT_LINES;
/// Most bytes in one report line.
const MAX_REPORT_BYTES: usize = 512;
const MAX_SELECTION: usize = 65_536;
const ARGUMENT_LIMITS: JsonLimits = JsonLimits {
    noun: "editor.call argument",
    depth: 32,
    entries: 1_000_000,
    string_bytes: 1024 * 1024,
};

/// What a running editor script can reach in the editor.
pub trait EditorScriptHost {
    /// Selected object ids, the active object first.
    fn selection(&mut self) -> Vec<String>;
    /// Replace the selection. The first id becomes the active object.
    fn select(&mut self, ids: Vec<String>) -> Result<(), String>;
    /// Run an allowed operation. The editor fills the session guards.
    fn call(&mut self, operation: &str, args: Json) -> Result<Json, String>;
    fn print(&mut self, line: String);
    /// A line `editor.report` or `editor.report_object` added during a run
    /// from the Script Panels pane. Other runs print instead.
    fn report(&mut self, line: EditorScriptReportLine);
    /// `editor.write_asset(path, text, { overwrite = true })`: create or
    /// replace one text file under the project's Assets folder. `path` is
    /// relative to Assets; the editor checks it, the size and the run's
    /// totals, and keeps the file only if the run succeeds.
    fn write_asset(&mut self, path: &str, text: &[u8], overwrite: bool) -> Result<(), String>;
    /// `editor.read_asset(path)`: one UTF-8 text file under Assets, with
    /// what this run wrote to it.
    fn read_asset(&mut self, path: &str) -> Result<String, String>;
}

/// One line of a panel run's report. `object` is set by
/// `editor.report_object`: clicking the line selects that object.
#[derive(Clone, Debug, PartialEq)]
pub struct EditorScriptReportLine {
    pub object: Option<String>,
    pub text: String,
}

fn limits() -> Limits {
    Limits {
        binding_instructions: INSTRUCTIONS,
        tick_instructions: INSTRUCTIONS,
        memory_bytes: MEMORY_BYTES,
        ..Limits::default()
    }
}

/// Most `arguments` a script declares.
pub const MAX_EDITOR_SCRIPT_ARGUMENTS: usize = 16;
/// Most Inspector buttons a script declares.
pub const MAX_EDITOR_SCRIPT_BUTTONS: usize = 8;
const MAX_BUTTON_CHARS: usize = 40;
const MAX_SCRIPT_MATCH_BYTES: usize = 256;

/// What a script file declares, read once per file text. Plain data: the
/// editor draws menus, dialogs and Inspector buttons from it without Lua.
#[derive(Clone, Debug, PartialEq)]
pub struct EditorScriptDeclaration {
    pub name: String,
    /// `arguments`, in the order the file writes them, with their defaults.
    pub arguments: Vec<(String, PropertyValue)>,
    /// The range or options an argument declares, by name.
    pub argument_hints: PropertyHints,
    pub inspector: Option<EditorScriptInspector>,
    /// `panel = { buttons = { ... } }`: the script is a tool in the Script
    /// Panels pane.
    pub panel: Option<EditorScriptPanel>,
    /// `menu = true`: a panel script is also listed in Tools.
    pub menu: bool,
    /// `shortcut = "Ctrl+Alt+G"`: the keys that run the command.
    pub shortcut: Option<EditorScriptShortcut>,
    /// `gizmos = { script = "door.lua", draw = function(draw, object) ... end }`:
    /// shapes in the Scene view for every object using that Script.
    pub gizmos: Option<EditorScriptGizmos>,
    /// Whether the file has a `run` function. A file with only `gizmos`
    /// is not a command.
    pub runs: bool,
    /// What the file declares that was ignored, for one Console warning
    /// each. The script still loads.
    pub warnings: Vec<String>,
}

impl EditorScriptDeclaration {
    /// Whether Tools and the command palette list the script. A panel
    /// script is listed only when it also sets `menu = true`.
    pub fn in_tools(&self) -> bool {
        self.runs && (self.panel.is_none() || self.menu)
    }

    /// Refuse a value outside an argument's range or options, naming them.
    pub fn check_arguments(&self, values: &[(String, PropertyValue)]) -> Result<(), String> {
        for (name, value) in values {
            if let Some(hint) = self
                .argument_hints
                .get(name)
                .filter(|hint| !hint.allows(value))
            {
                return Err(format!(
                    "argument {} needs {}",
                    printable(name),
                    hint.describe()
                ));
            }
        }
        Ok(())
    }
}

/// `gizmos = { script = "door.lua", selected_only = false, draw = ... }`.
/// The `draw` function itself is read again at each pass.
#[derive(Clone, Debug, PartialEq)]
pub struct EditorScriptGizmos {
    pub script: String,
    pub selected_only: bool,
}

/// `panel = { buttons = { "Refresh" } }`: the buttons the pane shows.
#[derive(Clone, Debug, PartialEq)]
pub struct EditorScriptPanel {
    pub buttons: Vec<String>,
}

/// `inspector = { script = "door.lua", buttons = { "Open" } }`: buttons on
/// every object with a Script whose file is `script`.
#[derive(Clone, Debug, PartialEq)]
pub struct EditorScriptInspector {
    pub script: String,
    pub buttons: Vec<String>,
}

/// Why a script runs: `run`'s third parameter. Tools runs have neither.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EditorScriptContext {
    pub object: Option<String>,
    pub button: Option<String>,
}

/// Evaluate a script file and return what it declares, without running it.
/// `chunk` names the file in error messages.
pub fn inspect_editor_script(chunk: &str, source: &str) -> Result<EditorScriptDeclaration, String> {
    let mut engine = Engine::new(limits()).map_err(|error| error.message)?;
    engine.begin().map_err(|error| error.message)?;
    let main = engine
        .compile_lua(chunk, source)
        .map_err(|error| short(&error.message))?;
    let evaluate = || -> mlua::Result<EditorScriptDeclaration> {
        let environment = engine.component_cache.new_environment(&engine.lua)?;
        environment.raw_set(
            "print",
            engine.lua.create_function(|_, _: MultiValue| Ok(()))?,
        )?;
        main.set_environment(environment)?;
        let value = main.call::<Value>(())?;
        let (name, run) = declaration(value.clone())?;
        let Value::Table(module) = value else {
            unreachable!("declaration accepts only a table");
        };
        let gizmos = gizmos(module.raw_get::<Value>("gizmos")?)?;
        if run.is_none() {
            if gizmos.is_none() {
                return Err(mlua::Error::runtime(
                    "an editor script needs run = function(editor) ... end, or gizmos",
                ));
            }
            for field in ["inspector", "panel", "shortcut"] {
                if !module.raw_get::<Value>(field)?.is_nil() {
                    return Err(mlua::Error::runtime(format!(
                        "{field} needs run = function(editor) ... end in the same script"
                    )));
                }
            }
        }
        let (arguments, argument_hints) = match module.raw_get::<Value>("arguments")? {
            Value::Nil => Default::default(),
            Value::Table(table) => {
                let declared = declared(table, "argument", MAX_EDITOR_SCRIPT_ARGUMENTS)?;
                if let Some(name) = declared.values.iter().find_map(|(name, value)| {
                    matches!(value, PropertyValue::Curve(_)).then_some(name)
                }) {
                    return Err(mlua::Error::runtime(format!(
                        "argument {name:?} is a curve; editor script arguments cannot be curves"
                    )));
                }
                (
                    ordered(&engine.lua, source, "arguments", declared.values),
                    declared.hints,
                )
            }
            _ => {
                return Err(mlua::Error::runtime(
                    "arguments needs a table such as { count = 20 }",
                ))
            }
        };
        let menu = match module.raw_get::<Value>("menu")? {
            Value::Nil => false,
            Value::Boolean(menu) => menu,
            _ => return Err(mlua::Error::runtime("menu needs true or false")),
        };
        let mut warnings = Vec::new();
        let shortcut = match module.raw_get::<Value>("shortcut")? {
            Value::Nil => None,
            Value::String(text) => match EditorScriptShortcut::parse(&text.to_string_lossy()) {
                Ok(shortcut) => Some(shortcut),
                Err(error) => {
                    warnings.push(error);
                    None
                }
            },
            _ => {
                warnings.push(
                    "shortcut needs a text such as \"Ctrl+Alt+G\"; the script runs from Tools"
                        .into(),
                );
                None
            }
        };
        Ok(EditorScriptDeclaration {
            name,
            arguments,
            argument_hints,
            inspector: inspector(module.raw_get::<Value>("inspector")?)?,
            panel: panel(module.raw_get::<Value>("panel")?)?,
            menu,
            shortcut,
            gizmos,
            runs: run.is_some(),
            warnings,
        })
    };
    evaluate().map_err(|error| {
        short(
            &engine
                .error(error, Phase::Module, DiagnosticCode::Runtime)
                .message,
        )
    })
}

/// Run a script's `run(editor, args, context)` function against `host`.
/// `arguments` are the values for its declared arguments. An error, a
/// refused operation or the instruction budget ends the run with a message;
/// the caller rolls back what the run changed.
pub fn run_editor_script(
    chunk: &str,
    source: &str,
    arguments: &[(String, PropertyValue)],
    context: &EditorScriptContext,
    host: &mut dyn EditorScriptHost,
) -> Result<(), String> {
    run(chunk, source, arguments, context, false, host)
}

/// Run a script from the Script Panels pane: `context.button` is the
/// pressed label, `context.panel` is true, and `editor.report` lines go to
/// `host.report`.
pub fn run_editor_panel_script(
    chunk: &str,
    source: &str,
    arguments: &[(String, PropertyValue)],
    button: &str,
    host: &mut dyn EditorScriptHost,
) -> Result<(), String> {
    let context = EditorScriptContext {
        object: None,
        button: Some(button.to_owned()),
    };
    run(chunk, source, arguments, &context, true, host)
}

fn run(
    chunk: &str,
    source: &str,
    arguments: &[(String, PropertyValue)],
    context: &EditorScriptContext,
    panel: bool,
    host: &mut dyn EditorScriptHost,
) -> Result<(), String> {
    check_arguments(arguments)?;
    let mut engine = Engine::new(limits()).map_err(|error| error.message)?;
    engine.begin().map_err(|error| error.message)?;
    let main = engine
        .compile_lua(chunk, source)
        .map_err(|error| short(&error.message))?;
    let host = RefCell::new(host);
    let lines = Cell::new(0usize);
    let reported = Cell::new(0usize);
    let calls = Cell::new(0usize);
    let lua = &engine.lua;
    // The Console's line budget, shared by print and reports outside panels.
    let print = |line: &dyn Fn() -> mlua::Result<String>| -> mlua::Result<()> {
        let count = lines.get() + 1;
        lines.set(count);
        if count > MAX_PRINT_LINES + 1 {
            return Ok(());
        }
        let line = if count > MAX_PRINT_LINES {
            format!("Further output dropped after {MAX_PRINT_LINES} lines.")
        } else {
            truncate(line()?, MAX_PRINT_BYTES)
        };
        host.borrow_mut().print(line);
        Ok(())
    };
    let report = |object: Option<String>, text: Value| -> mlua::Result<()> {
        if !panel {
            return print(&|| text.to_string());
        }
        let count = reported.get() + 1;
        reported.set(count);
        if count > MAX_REPORT_LINES + 1 {
            return Ok(());
        }
        let line = if count > MAX_REPORT_LINES {
            EditorScriptReportLine {
                object: None,
                text: format!("Report truncated after {MAX_REPORT_LINES} lines."),
            }
        } else {
            EditorScriptReportLine {
                object,
                text: truncate(one_line(&text.to_string()?), MAX_REPORT_BYTES),
            }
        };
        host.borrow_mut().report(line);
        Ok(())
    };
    let result = lua.scope(|scope| {
        let environment = engine.component_cache.new_environment(lua)?;
        environment.raw_set(
            "print",
            scope.create_function(|_, values: MultiValue| {
                print(&|| {
                    Ok(values
                        .iter()
                        .map(Value::to_string)
                        .collect::<mlua::Result<Vec<_>>>()?
                        .join("\t"))
                })
            })?,
        )?;
        main.set_environment(environment)?;
        let (_, Some(run)) = declaration(main.call::<Value>(())?)? else {
            return Err(mlua::Error::runtime(
                "this script only draws gizmos; it has no run function",
            ));
        };

        let editor = lua.create_table_with_capacity(0, 7)?;
        editor.raw_set(
            "write_asset",
            scope.create_function(|_, (path, text, options): (Value, Value, Value)| {
                let (Value::String(path), Value::String(text)) = (&path, &text) else {
                    return Err(mlua::Error::runtime(
                        "editor.write_asset needs a path and a text, such as (\"Data/levels.lua\", text)",
                    ));
                };
                let overwrite = overwrite_option(options)?;
                let path = path_text(path, "editor.write_asset")?;
                host.borrow_mut()
                    .write_asset(&path, &text.as_bytes(), overwrite)
                    .map_err(|error| mlua::Error::runtime(format!("editor.write_asset: {error}")))
            })?,
        )?;
        editor.raw_set(
            "read_asset",
            scope.create_function(|lua, path: Value| {
                let Value::String(path) = &path else {
                    return Err(mlua::Error::runtime(
                        "editor.read_asset needs a path, such as \"Data/levels.lua\"",
                    ));
                };
                let path = path_text(path, "editor.read_asset")?;
                let text = host
                    .borrow_mut()
                    .read_asset(&path)
                    .map_err(|error| mlua::Error::runtime(format!("editor.read_asset: {error}")))?;
                lua.create_string(text)
            })?,
        )?;
        editor.raw_set(
            "report",
            scope.create_function(|_, text: Value| report(None, text))?,
        )?;
        editor.raw_set(
            "report_object",
            scope.create_function(|_, (id, text): (Value, Value)| {
                let id = match &id {
                    Value::String(id) => id.to_str()?.to_owned(),
                    _ => String::new(),
                };
                if rot_scene::validate_id(&id).is_err() {
                    return Err(mlua::Error::runtime(
                        "editor.report_object needs an object id and text",
                    ));
                }
                report(Some(id), text)
            })?,
        )?;
        editor.raw_set(
            "selection",
            scope.create_function(|lua, ()| {
                lua.create_sequence_from(host.borrow_mut().selection())
            })?,
        )?;
        editor.raw_set(
            "select",
            scope.create_function(|_, ids: Value| {
                let ids = id_list(ids)?;
                host.borrow_mut()
                    .select(ids)
                    .map_err(|error| mlua::Error::runtime(format!("editor.select: {error}")))
            })?,
        )?;
        editor.raw_set(
            "call",
            scope.create_function(|lua, (operation, args): (Value, Value)| {
                let Value::String(operation) = operation else {
                    return Err(mlua::Error::runtime(
                        "editor.call needs an operation name string",
                    ));
                };
                let operation = operation.to_str()?.to_owned();
                if !EDITOR_SCRIPT_OPERATIONS.contains(&operation.as_str()) {
                    return Err(mlua::Error::runtime(format!(
                        "editor.call: {} is not available to editor scripts",
                        printable(&operation)
                    )));
                }
                let count = calls.get() + 1;
                calls.set(count);
                if count > MAX_CALLS {
                    return Err(mlua::Error::runtime(format!(
                        "editor scripts make at most {MAX_CALLS} editor.call calls per run"
                    )));
                }
                let args = match args {
                    Value::Nil => Json::Object(Default::default()),
                    Value::Table(_) => match to_json(&args, &ARGUMENT_LIMITS)? {
                        Json::Array(items) if items.is_empty() => Json::Object(Default::default()),
                        args @ Json::Object(_) => args,
                        _ => return Err(arguments_error()),
                    },
                    _ => return Err(arguments_error()),
                };
                let result = host.borrow_mut().call(&operation, args);
                match result {
                    Ok(value) => to_lua(lua, &value, None),
                    Err(error) => Err(mlua::Error::runtime(format!("{operation}: {error}"))),
                }
            })?,
        )?;
        let args = lua.create_table_with_capacity(0, arguments.len())?;
        for (name, value) in arguments {
            args.raw_set(name.as_str(), argument_value(lua, value)?)?;
        }
        let details = lua.create_table_with_capacity(0, 3)?;
        details.raw_set("object", context.object.as_deref())?;
        details.raw_set("button", context.button.as_deref())?;
        details.raw_set("panel", panel)?;
        run.call::<()>((editor, args, details))
    });
    result.map_err(|error| {
        short(
            &engine
                .error(error, Phase::Module, DiagnosticCode::Runtime)
                .message,
        )
    })
}

/// A path argument as text. The editor checks what it names.
fn path_text(path: &mlua::LuaString, call: &str) -> mlua::Result<String> {
    path.to_str()
        .map(|path| path.to_owned())
        .map_err(|_| mlua::Error::runtime(format!("{call}: the path is not UTF-8 text")))
}

/// `editor.write_asset`'s optional third argument: `{ overwrite = true }`.
fn overwrite_option(options: Value) -> mlua::Result<bool> {
    let invalid =
        || mlua::Error::runtime("editor.write_asset options are { overwrite = true } or nothing");
    let table = match options {
        Value::Nil => return Ok(false),
        Value::Table(table) => table,
        _ => return Err(invalid()),
    };
    let mut overwrite = false;
    for pair in table.pairs::<Value, Value>() {
        match pair? {
            (Value::String(key), Value::Boolean(value)) if *key.as_bytes() == *b"overwrite" => {
                overwrite = value;
            }
            _ => return Err(invalid()),
        }
    }
    Ok(overwrite)
}

fn arguments_error() -> mlua::Error {
    mlua::Error::runtime("editor.call arguments are a table with string keys")
}

/// The values a run receives obey the Script property limits.
fn check_arguments(arguments: &[(String, PropertyValue)]) -> Result<(), String> {
    if arguments.len() > MAX_EDITOR_SCRIPT_ARGUMENTS {
        return Err(format!(
            "an editor script takes at most {MAX_EDITOR_SCRIPT_ARGUMENTS} arguments"
        ));
    }
    for (name, value) in arguments {
        rot_scene::validate_id(name)
            .and_then(|()| value.validate())
            .map_err(|error| format!("argument {}: {error}", printable(name)))?;
        if matches!(value, PropertyValue::SensorRef(_) | PropertyValue::Curve(_)) {
            return Err(format!(
                "argument {} has a type arguments cannot have",
                printable(name)
            ));
        }
    }
    Ok(())
}

/// An argument as Lua sees it. A reference is its id, or "" when empty.
pub(crate) fn argument_value(lua: &mlua::Lua, value: &PropertyValue) -> mlua::Result<Value> {
    Ok(match value {
        PropertyValue::Number(number) => Value::Number(*number),
        PropertyValue::Bool(value) => Value::Boolean(*value),
        PropertyValue::Text(text) | PropertyValue::SensorRef(text) => {
            Value::String(lua.create_string(text)?)
        }
        PropertyValue::Vec3(vector) => Value::Table(lua.create_sequence_from(*vector)?),
        PropertyValue::TextList(entries) => {
            Value::Table(lua.create_sequence_from(entries.iter().map(String::as_str))?)
        }
        PropertyValue::NumberList(entries) => {
            Value::Table(lua.create_sequence_from(entries.iter().copied())?)
        }
        // Run arguments refuse curves; gizmos read a Script's curve as Play does.
        PropertyValue::Curve(curve) => {
            Value::UserData(lua.create_userdata(crate::lua_curve::CurveHandle(curve.clone()))?)
        }
        // As a single reference: each entry is its ID, or "" when empty.
        PropertyValue::ObjectList(entries)
        | PropertyValue::AssetList(entries)
        | PropertyValue::PrefabList(entries)
        | PropertyValue::SceneList(entries) => Value::Table(
            lua.create_sequence_from(entries.iter().map(|entry| entry.as_deref().unwrap_or("")))?,
        ),
        PropertyValue::ObjectRef(_)
        | PropertyValue::AssetRef(_)
        | PropertyValue::PrefabRef(_)
        | PropertyValue::SceneRef(_)
        | PropertyValue::SoundRef(_) => {
            Value::String(lua.create_string(value.reference_id().unwrap_or_default())?)
        }
    })
}

/// The optional `inspector` table: a script file name and 1 to 8 labels.
fn inspector(value: Value) -> mlua::Result<Option<EditorScriptInspector>> {
    let table =
        match value {
            Value::Nil => return Ok(None),
            Value::Table(table) => table,
            _ => return Err(mlua::Error::runtime(
                "inspector needs a table such as { script = \"door.lua\", buttons = { \"Open\" } }",
            )),
        };
    let script = script_name(&table, "inspector.script")?;
    let buttons = button_list(table.raw_get::<Value>("buttons")?, "inspector.buttons")?;
    Ok(Some(EditorScriptInspector { script, buttons }))
}

/// The file name a `script` field gives, such as "door.lua".
fn script_name(table: &mlua::Table, field: &str) -> mlua::Result<String> {
    let script = match table.raw_get::<Value>("script")? {
        Value::String(script) => script.to_str()?.trim().to_owned(),
        _ => String::new(),
    };
    if script.is_empty()
        || script.len() > MAX_SCRIPT_MATCH_BYTES
        || script.chars().any(char::is_control)
    {
        return Err(mlua::Error::runtime(format!(
            "{field} needs the file name of a script, such as \"door.lua\""
        )));
    }
    Ok(script)
}

/// The optional `gizmos` table: a script file name, `selected_only` and
/// the `draw` function.
fn gizmos(value: Value) -> mlua::Result<Option<EditorScriptGizmos>> {
    let table = match value {
        Value::Nil => return Ok(None),
        Value::Table(table) => table,
        _ => {
            return Err(mlua::Error::runtime(
                "gizmos needs a table such as { script = \"door.lua\", draw = function(draw, object) ... end }",
            ))
        }
    };
    let script = script_name(&table, "gizmos.script")?;
    let selected_only = match table.raw_get::<Value>("selected_only")? {
        Value::Nil => false,
        Value::Boolean(value) => value,
        _ => {
            return Err(mlua::Error::runtime(
                "gizmos.selected_only needs true or false",
            ))
        }
    };
    if !matches!(table.raw_get::<Value>("draw")?, Value::Function(_)) {
        return Err(mlua::Error::runtime(
            "gizmos.draw needs a function such as function(draw, object) ... end",
        ));
    }
    Ok(Some(EditorScriptGizmos {
        script,
        selected_only,
    }))
}

/// The optional `panel` table: 1 to 8 button labels.
fn panel(value: Value) -> mlua::Result<Option<EditorScriptPanel>> {
    let table = match value {
        Value::Nil => return Ok(None),
        Value::Table(table) => table,
        _ => {
            return Err(mlua::Error::runtime(
                "panel needs a table such as { buttons = { \"Refresh\" } }",
            ))
        }
    };
    let buttons = button_list(table.raw_get::<Value>("buttons")?, "panel.buttons")?;
    Ok(Some(EditorScriptPanel { buttons }))
}

/// A list of 1 to 8 different, trimmed labels of at most 40 characters.
fn button_list(value: Value, field: &str) -> mlua::Result<Vec<String>> {
    let invalid = || {
        mlua::Error::runtime(format!(
            "{field} needs a list of 1 to {MAX_EDITOR_SCRIPT_BUTTONS} different labels of at most {MAX_BUTTON_CHARS} characters"
        ))
    };
    let Value::Table(list) = value else {
        return Err(invalid());
    };
    let length = list.raw_len();
    if length == 0 || length > MAX_EDITOR_SCRIPT_BUTTONS {
        return Err(invalid());
    }
    let mut buttons: Vec<String> = Vec::with_capacity(length);
    for pair in list.pairs::<Value, Value>() {
        let (Value::Integer(index), Value::String(label)) = pair? else {
            return Err(invalid());
        };
        let label = label.to_str()?.trim().to_owned();
        if index != buttons.len() as i64 + 1
            || label.is_empty()
            || label.chars().count() > MAX_BUTTON_CHARS
            || label.chars().any(char::is_control)
            || buttons.contains(&label)
        {
            return Err(invalid());
        }
        buttons.push(label);
    }
    if buttons.len() != length {
        return Err(invalid());
    }
    Ok(buttons)
}

/// The `{ name = ..., run = function(editor) ... end }` table a file
/// returns. `run` may be missing; the caller decides whether it may.
pub(crate) fn declaration(value: Value) -> mlua::Result<(String, Option<Function>)> {
    let Value::Table(module) = value else {
        return Err(mlua::Error::runtime(
            "an editor script returns { name = \"...\", run = function(editor, args, context) ... end }",
        ));
    };
    let name = match module.raw_get::<Value>("name")? {
        Value::String(name) => name.to_str()?.trim().to_owned(),
        _ => String::new(),
    };
    if name.is_empty()
        || name.chars().count() > MAX_NAME_CHARS
        || name.chars().any(char::is_control)
    {
        return Err(mlua::Error::runtime(format!(
            "an editor script needs a name of 1 to {MAX_NAME_CHARS} characters"
        )));
    }
    match module.raw_get::<Value>("run")? {
        Value::Function(run) => Ok((name, Some(run))),
        Value::Nil => Ok((name, None)),
        _ => Err(mlua::Error::runtime(
            "an editor script needs run = function(editor) ... end",
        )),
    }
}

fn id_list(ids: Value) -> mlua::Result<Vec<String>> {
    let invalid = || mlua::Error::runtime("editor.select takes a list of object ids");
    let Value::Table(table) = ids else {
        return Err(invalid());
    };
    let length = table.raw_len();
    if length > MAX_SELECTION {
        return Err(invalid());
    }
    let mut list = Vec::with_capacity(length);
    for pair in table.pairs::<Value, Value>() {
        match pair? {
            (Value::Integer(index), Value::String(id))
                if index >= 1 && index as usize <= length =>
            {
                list.push((index, id.to_str()?.to_owned()));
            }
            _ => return Err(invalid()),
        }
    }
    if list.len() != length {
        return Err(invalid());
    }
    list.sort_unstable_by_key(|(index, _)| *index);
    Ok(list.into_iter().map(|(_, id)| id).collect())
}

fn printable(name: &str) -> String {
    if name.len() <= 64 && name.chars().all(|c| c.is_ascii_graphic()) {
        name.to_owned()
    } else {
        "this operation".into()
    }
}

/// A report line shows on one row: line breaks and other control
/// characters except tabs become spaces.
fn one_line(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() && c != '\t' { ' ' } else { c })
        .collect()
}

pub(crate) fn truncate(mut line: String, max: usize) -> String {
    if line.len() > max {
        let mut end = max;
        while !line.is_char_boundary(end) {
            end -= 1;
        }
        line.truncate(end);
        line.push('…');
    }
    line
}

/// The message without Lua's stack traceback, which names engine internals.
pub(crate) fn short(message: &str) -> String {
    let message = message
        .split("\nstack traceback:")
        .next()
        .unwrap_or(message)
        .trim();
    message
        .strip_prefix("runtime error: ")
        .unwrap_or(message)
        .to_owned()
}

#[cfg(test)]
#[path = "editor_script_tests.rs"]
mod tests;
