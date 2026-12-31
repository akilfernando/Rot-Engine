//! Editor scripts: project Lua files in `Editor/` that edit the open scene
//! when the creator runs them from the Tools menu. They use the gameplay
//! sandbox (no `io`, `os`, `load`, `require` or `debug`), plus `print` and an
//! `editor` table that reaches the scene only through an allowlist of the
//! operations AI apps use, and the project's Assets folder only through
//! `editor.write_asset` and `editor.read_asset`, whose paths and sizes the
//! editor checks, and `copy_asset`, `move_asset`, `delete_asset` and
//! `create_material`, which the editor stages until the run succeeds. Game
//! scripts never get this table. The instruction budget is the only stop,
//! because a script runs on the editor's UI thread.
//!
//! A gizmo handle's `gizmos.on_handle(editor, object, id, value)` runs the
//! same way as `run`, with the same `editor` table (`run_editor_handle`).
use std::cell::{Cell, RefCell};

use mlua::{Function, MultiValue, Value};
use rot_scene::PropertyValue;
use serde_json::Value as Json;

use crate::editor_gizmos::{object_table, EditorGizmoObject, EditorHandleValue};
pub use crate::editor_script_hooks::EditorScriptHooks;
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
pub(crate) const MAX_PRINT_LINES: usize = 1_000;
pub(crate) const MAX_PRINT_BYTES: usize = 4_096;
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
    /// Selected object ids, the active object first, or why there is no
    /// selection to read.
    fn selection(&mut self) -> Result<Vec<String>, String>;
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
    /// `editor.copy_asset(from, to)`: copy one file under Assets, with its
    /// import settings under new ids, when the run succeeds.
    fn copy_asset(&mut self, _from: &str, _to: &str) -> Result<(), String> {
        Err(UNAVAILABLE.into())
    }
    /// `editor.move_asset(from, to)`: move one file and its import
    /// settings, keeping its ids, when the run succeeds.
    fn move_asset(&mut self, _from: &str, _to: &str) -> Result<(), String> {
        Err(UNAVAILABLE.into())
    }
    /// `editor.delete_asset(path)`: move one file and its import settings
    /// to the project's trash when the run succeeds.
    fn delete_asset(&mut self, _path: &str) -> Result<(), String> {
        Err(UNAVAILABLE.into())
    }
    /// `editor.create_material(path)`: write a new material file when the
    /// run succeeds.
    fn create_material(&mut self, _path: &str) -> Result<(), String> {
        Err(UNAVAILABLE.into())
    }
}

const UNAVAILABLE: &str = "this call is not available here";

/// One line of a panel run's report. `object` is set by
/// `editor.report_object`: clicking the line selects that object.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EditorScriptReportLine {
    pub object: Option<String>,
    /// The line, a heading or a row's label. Empty for a separator.
    pub text: String,
    pub kind: EditorScriptReportKind,
}

/// How the Script Panels pane lays out a report line.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum EditorScriptReportKind {
    /// `editor.report` and `editor.report_object`.
    #[default]
    Text,
    /// `editor.report_heading(text)`.
    Heading,
    /// `editor.report_row(label, value)`: `text` is the label.
    Row { value: String },
    /// `editor.report_separator()`.
    Separator,
    /// `editor.report_progress(label, fraction)`: `fraction` is 0 to 1.
    Progress { fraction: f64 },
}

impl EditorScriptReportLine {
    /// The line as one plain text line, for the Console.
    pub fn plain(&self) -> String {
        match &self.kind {
            EditorScriptReportKind::Text | EditorScriptReportKind::Heading => self.text.clone(),
            EditorScriptReportKind::Row { value } => format!("{}: {value}", self.text),
            EditorScriptReportKind::Separator => "----".into(),
            EditorScriptReportKind::Progress { fraction } => {
                format!("{}: {:.0}%", self.text, fraction * 100.0)
            }
        }
    }
}

<<<<<<< HEAD
pub(crate) fn limits() -> Limits {
||||||| 81a32e3e7
fn limits() -> Limits {
=======
/// The limits of an editor script and of the Lua code of a play test.
pub(crate) fn limits() -> Limits {
>>>>>>> f41963b2682ca7441db12c10e00d8dcbaf283bf5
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
    /// `panel = { ..., draw = function(canvas, context) ... end }`: the
    /// panel draws a box under its buttons.
    pub panel_draw: Option<EditorScriptDrawing>,
    /// `inspector = { script = "door.lua", draw = function(canvas, object,
    /// properties) ... end }`: a box at the end of every matching Script
    /// section. `inspector.buttons` may then be left out.
    pub inspector_draw: Option<EditorScriptDrawing>,
    /// `import = function(asset) ... end` and `build = { before = ...,
    /// after = ... }`: what runs at an import and around a build.
    pub hooks: EditorScriptHooks,
    /// Whether the file has a `run` function. A file with only `gizmos`,
    /// an Inspector drawing, `import` or `build` is not a command.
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
    /// `on_handle = function(editor, object, id, value) ... end`: the file
    /// may draw handles.
    pub on_handle: bool,
}

/// A `draw` function beside `panel` or `inspector`, and the height of the
/// box it draws in. The function itself is read again at each pass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EditorScriptDrawing {
    /// In points, from 16 to 240; 120 when the script gives none.
    pub height: f32,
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
        let hooks = crate::editor_script_hooks::hooks(&module)?;
        let mut warnings = Vec::new();
        let inspector_value = module.raw_get::<Value>("inspector")?;
        let panel_value = module.raw_get::<Value>("panel")?;
        let inspector_draw = drawing(&inspector_value, "inspector", &mut warnings)?;
        let panel_draw = drawing(&panel_value, "panel", &mut warnings)?;
        // An Inspector drawing without buttons runs nothing.
        let draw_only = match &inspector_value {
            Value::Table(table) => {
                inspector_draw.is_some() && table.raw_get::<Value>("buttons")?.is_nil()
            }
            _ => false,
        };
        if run.is_none() {
            if gizmos.is_none() && !draw_only && !hooks.any() {
                return Err(mlua::Error::runtime(
                    "an editor script needs run = function(editor) ... end, or gizmos, import or build",
                ));
            }
            for field in ["inspector", "panel", "shortcut"] {
                if field == "inspector" && draw_only {
                    continue;
                }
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
                if let Some(name) = declared.values.iter().find_map(|(name, value)| {
                    matches!(value, PropertyValue::Group(_)).then_some(name)
                }) {
                    return Err(mlua::Error::runtime(format!(
                        "argument {name:?} is a group; editor script arguments cannot be groups"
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
            inspector: inspector(inspector_value, draw_only)?,
            panel: panel(panel_value)?,
            menu,
            shortcut,
            gizmos,
            panel_draw,
            inspector_draw,
            hooks,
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
    let entry = Entry::Run {
        arguments,
        context,
        panel: false,
    };
    run(chunk, source, entry, host)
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
    let entry = Entry::Run {
        arguments,
        context: &context,
        panel: true,
    };
    run(chunk, source, entry, host)
}

/// Run a file's `gizmos.on_handle(editor, object, id, value)` after the
/// creator released handle `id` of `object` at `value`. It has the same
/// `editor` table, budgets and rollback as `run`.
pub fn run_editor_handle(
    chunk: &str,
    source: &str,
    object: &EditorGizmoObject,
    id: &str,
    value: &EditorHandleValue,
    host: &mut dyn EditorScriptHost,
) -> Result<(), String> {
    run(chunk, source, Entry::Handle { object, id, value }, host)
}

/// Which function a run calls.
enum Entry<'a> {
    Run {
        arguments: &'a [(String, PropertyValue)],
        context: &'a EditorScriptContext,
        panel: bool,
    },
    Handle {
        object: &'a EditorGizmoObject,
        id: &'a str,
        value: &'a EditorHandleValue,
    },
}

fn run(
    chunk: &str,
    source: &str,
    entry: Entry,
    host: &mut dyn EditorScriptHost,
) -> Result<(), String> {
    let panel = matches!(entry, Entry::Run { panel: true, .. });
    if let Entry::Run { arguments, .. } = &entry {
        check_arguments(arguments)?;
    }
    let mut engine = Engine::new(limits()).map_err(|error| error.message)?;
    engine.begin().map_err(|error| error.message)?;
    let main = engine
        .compile_lua(chunk, source)
        .map_err(|error| short(&error.message))?;
    let host = RefCell::new(host);
    let host = &host;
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
    let report = |line: EditorScriptReportLine| -> mlua::Result<()> {
        if !panel {
            return print(&|| Ok(line.plain()));
        }
        let count = reported.get() + 1;
        reported.set(count);
        if count > MAX_REPORT_LINES + 1 {
            return Ok(());
        }
        let line = if count > MAX_REPORT_LINES {
            EditorScriptReportLine {
                text: format!("Report truncated after {MAX_REPORT_LINES} lines."),
                ..Default::default()
            }
        } else {
            line
        };
        host.borrow_mut().report(line);
        Ok(())
    };
    let line_text = |text: &Value| -> mlua::Result<String> {
        Ok(truncate(one_line(&text.to_string()?), MAX_REPORT_BYTES))
    };
    let text_line = |object: Option<String>, text: Value| -> mlua::Result<()> {
        if !panel {
            return print(&|| text.to_string());
        }
        report(EditorScriptReportLine {
            object,
            text: line_text(&text)?,
            kind: EditorScriptReportKind::Text,
        })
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
        let module = main.call::<Value>(())?;
        let (_, run) = declaration(module.clone())?;
        let function = match &entry {
            Entry::Run { .. } => run.ok_or_else(|| {
                mlua::Error::runtime("this script has no run function")
            })?,
            Entry::Handle { .. } => handle_function(&module)?,
        };

        let editor = lua.create_table_with_capacity(0, 15)?;
        for (name, call) in [
            ("copy_asset", FileCall::Copy),
            ("move_asset", FileCall::Move),
        ] {
            editor.raw_set(
                name,
                scope.create_function(move |_, (from, to): (Value, Value)| {
                    let (Value::String(from), Value::String(to)) = (&from, &to) else {
                        return Err(mlua::Error::runtime(format!(
                            "editor.{name} needs two paths, such as (\"Kits/crate.glb\", \"Archive/crate.glb\")"
                        )));
                    };
                    let from = path_text(from, name)?;
                    let to = path_text(to, name)?;
                    let mut host = host.borrow_mut();
                    match call {
                        FileCall::Copy => host.copy_asset(&from, &to),
                        _ => host.move_asset(&from, &to),
                    }
                    .map_err(|error| mlua::Error::runtime(format!("editor.{name}: {error}")))
                })?,
            )?;
        }
        for (name, call) in [
            ("delete_asset", FileCall::Delete),
            ("create_material", FileCall::Material),
        ] {
            editor.raw_set(
                name,
                scope.create_function(move |_, path: Value| {
                    let Value::String(path) = &path else {
                        return Err(mlua::Error::runtime(format!(
                            "editor.{name} needs a path, such as \"Materials/Rust.material.json\""
                        )));
                    };
                    let path = path_text(path, name)?;
                    let mut host = host.borrow_mut();
                    match call {
                        FileCall::Delete => host.delete_asset(&path),
                        _ => host.create_material(&path),
                    }
                    .map_err(|error| mlua::Error::runtime(format!("editor.{name}: {error}")))
                })?,
            )?;
        }
        editor.raw_set(
            "report_heading",
            scope.create_function(|_, text: Value| {
                report(EditorScriptReportLine {
                    text: line_text(&text)?,
                    kind: EditorScriptReportKind::Heading,
                    ..Default::default()
                })
            })?,
        )?;
        editor.raw_set(
            "report_row",
            scope.create_function(|_, (label, value): (Value, Value)| {
                report(EditorScriptReportLine {
                    text: line_text(&label)?,
                    kind: EditorScriptReportKind::Row {
                        value: line_text(&value)?,
                    },
                    ..Default::default()
                })
            })?,
        )?;
        editor.raw_set(
            "report_separator",
            scope.create_function(|_, ()| {
                report(EditorScriptReportLine {
                    kind: EditorScriptReportKind::Separator,
                    ..Default::default()
                })
            })?,
        )?;
        editor.raw_set(
            "report_progress",
            scope.create_function(|_, (label, fraction): (Value, Value)| {
                let fraction = match fraction {
                    Value::Integer(value) => value as f64,
                    Value::Number(value) if value.is_finite() => value,
                    _ => {
                        return Err(mlua::Error::runtime(
                            "editor.report_progress needs a label and a number from 0 to 1",
                        ))
                    }
                };
                report(EditorScriptReportLine {
                    text: line_text(&label)?,
                    kind: EditorScriptReportKind::Progress {
                        fraction: fraction.clamp(0.0, 1.0),
                    },
                    ..Default::default()
                })
            })?,
        )?;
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
            scope.create_function(|_, text: Value| text_line(None, text))?,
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
                text_line(Some(id), text)
            })?,
        )?;
        editor.raw_set(
            "selection",
            scope.create_function(|lua, ()| {
                let ids = host.borrow_mut().selection().map_err(|error| {
                    mlua::Error::runtime(format!("editor.selection: {error}"))
                })?;
                lua.create_sequence_from(ids)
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
        match entry {
            Entry::Run {
                arguments,
                context,
                panel,
            } => {
                let args = lua.create_table_with_capacity(0, arguments.len())?;
                for (name, value) in arguments {
                    args.raw_set(name.as_str(), argument_value(lua, value)?)?;
                }
                let details = lua.create_table_with_capacity(0, 3)?;
                details.raw_set("object", context.object.as_deref())?;
                details.raw_set("button", context.button.as_deref())?;
                details.raw_set("panel", panel)?;
                function.call::<()>((editor, args, details))
            }
            Entry::Handle { object, id, value } => {
                let value = match value {
                    EditorHandleValue::Number(number) => Value::Number(*number),
                    EditorHandleValue::Point(point) => {
                        Value::Table(lua.create_sequence_from(*point)?)
                    }
                };
                function.call::<()>((editor, object_table(lua, object)?, id, value))
            }
        }
    });
    result.map_err(|error| {
        short(
            &engine
                .error(error, Phase::Module, DiagnosticCode::Runtime)
                .message,
        )
    })
}

/// The file calls that take paths.
#[derive(Clone, Copy)]
enum FileCall {
    Copy,
    Move,
    Delete,
    Material,
}

/// A file's `gizmos.on_handle` function.
fn handle_function(module: &Value) -> mlua::Result<Function> {
    let gizmos = match module {
        Value::Table(module) => module.raw_get::<Value>("gizmos")?,
        _ => Value::Nil,
    };
    let handle = match gizmos {
        Value::Table(gizmos) => gizmos.raw_get::<Value>("on_handle")?,
        _ => Value::Nil,
    };
    match handle {
        Value::Function(function) => Ok(function),
        _ => Err(mlua::Error::runtime(
            "this script no longer declares gizmos.on_handle",
        )),
    }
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
        if matches!(
            value,
            PropertyValue::SensorRef(_) | PropertyValue::Curve(_) | PropertyValue::Group(_)
        ) {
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
        // Run arguments refuse curves and groups; gizmos read a Script's
        // curve and group as Play does.
        PropertyValue::Curve(curve) => {
            Value::UserData(lua.create_userdata(crate::lua_curve::CurveHandle(curve.clone()))?)
        }
        PropertyValue::Group(fields) => {
            let table = lua.create_table_with_capacity(0, fields.len())?;
            for (name, field) in fields {
                table.raw_set(name.as_str(), argument_value(lua, field)?)?;
            }
            Value::Table(table)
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

/// `draw = function(...) ... end` and `height = 80` in a `panel` or
/// `inspector` table. A `draw` that is not a function, or a height outside
/// 16 to 240, is a warning: the script still loads.
fn drawing(
    value: &Value,
    place: &str,
    warnings: &mut Vec<String>,
) -> mlua::Result<Option<EditorScriptDrawing>> {
    use crate::editor_canvas::{DEFAULT_CANVAS_HEIGHT, MAX_CANVAS_HEIGHT, MIN_CANVAS_HEIGHT};
    let Value::Table(table) = value else {
        return Ok(None);
    };
    match table.raw_get::<Value>("draw")? {
        Value::Nil => return Ok(None),
        Value::Function(_) => {}
        _ => {
            warnings.push(format!(
                "{place}.draw needs a function such as function(canvas, ...) ... end; \
                 nothing is drawn"
            ));
            return Ok(None);
        }
    }
    let height = match table.raw_get::<Value>("height")? {
        Value::Nil => DEFAULT_CANVAS_HEIGHT,
        value => match crate::lua_debug_draw::number(&value).filter(|height| height.is_finite()) {
            Some(height) => {
                let fitted = (height as f32).clamp(MIN_CANVAS_HEIGHT, MAX_CANVAS_HEIGHT);
                if fitted != height as f32 {
                    warnings.push(format!(
                        "{place}.height is {MIN_CANVAS_HEIGHT} to {MAX_CANVAS_HEIGHT} points; \
                         {fitted} is used"
                    ));
                }
                fitted
            }
            None => {
                warnings.push(format!(
                    "{place}.height needs a number of points; {DEFAULT_CANVAS_HEIGHT} is used"
                ));
                DEFAULT_CANVAS_HEIGHT
            }
        },
    };
    Ok(Some(EditorScriptDrawing { height }))
}

/// The optional `inspector` table: a script file name and 1 to 8 labels,
/// which a table with a `draw` function may leave out.
fn inspector(value: Value, draw_only: bool) -> mlua::Result<Option<EditorScriptInspector>> {
    let table =
        match value {
            Value::Nil => return Ok(None),
            Value::Table(table) => table,
            _ => return Err(mlua::Error::runtime(
                "inspector needs a table such as { script = \"door.lua\", buttons = { \"Open\" } }",
            )),
        };
    let script = script_name(&table, "inspector.script")?;
    let buttons = if draw_only {
        Vec::new()
    } else {
        button_list(table.raw_get::<Value>("buttons")?, "inspector.buttons")?
    };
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
    let on_handle = match table.raw_get::<Value>("on_handle")? {
        Value::Nil => false,
        Value::Function(_) => true,
        _ => return Err(mlua::Error::runtime(
            "gizmos.on_handle needs a function such as function(editor, object, id, value) ... end",
        )),
    };
    Ok(Some(EditorScriptGizmos {
        script,
        selected_only,
        on_handle,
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
