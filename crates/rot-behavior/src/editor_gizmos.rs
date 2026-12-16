//! Gizmos from editor scripts: a file's `gizmos.draw(draw, object)` runs
//! once for each object whose Script uses the named file, and its calls to
//! `draw.line`, `ray`, `box`, `sphere` and `text` become shapes the Scene
//! view paints. The function runs in the gameplay sandbox with `print`
//! only: there is no `editor` table, so it cannot change the scene, the
//! selection or a file. Its values follow `host.debug`'s rules
//! (`lua_debug_draw.rs`); `duration` and `depth_test` are read and ignored.
//!
//! `draw.handle_position`, `handle_slider` and `handle_radius` add handles
//! the creator can drag. The pass only records them; the editor hit tests
//! and drags them, then runs the file's `gizmos.on_handle` as a command
//! (`run_editor_handle` in `editor_script.rs`).
use std::cell::{Cell, RefCell};

use mlua::{MultiValue, Value};
use rot_scene::debug_draw::DebugShape;
use rot_scene::PropertyValue;

use crate::editor_script::{argument_value, declaration, short, truncate};
use crate::lua_debug_draw::{number, point, shape, Call};
use crate::{DiagnosticCode, Engine, Limits, Phase};

/// Most objects one script draws for in a pass.
pub const MAX_GIZMO_OBJECTS: usize = 256;
/// Most shapes one pass draws, for every script together.
pub const MAX_GIZMO_SHAPES: usize = 1_024;
/// Most handles one pass draws, for every script together.
pub const MAX_GIZMO_HANDLES: usize = 64;
/// Longest handle id, in bytes.
const MAX_HANDLE_ID_BYTES: usize = 64;
const INSTRUCTIONS: u64 = 1_000_000;
const MEMORY_BYTES: usize = 16 * 1024 * 1024;
const MAX_PRINT_LINES: usize = 16;
const MAX_PRINT_BYTES: usize = 4_096;

/// What `object` holds for one call of `draw`.
#[derive(Clone, Debug, PartialEq)]
pub struct EditorGizmoObject {
    pub id: String,
    pub name: String,
    /// The id of the Script component that uses the gizmo's file.
    pub component: String,
    pub selected: bool,
    /// World position, rotation (radians about fixed X, then Y, then Z, as
    /// `world_transform` gives game scripts) and scale.
    pub position: [f64; 3],
    pub rotation: [f64; 3],
    pub scale: [f64; 3],
    /// The Script's values over its declared defaults.
    pub properties: Vec<(String, PropertyValue)>,
}

/// Which limit a warning is about. The editor shows each once per file text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EditorGizmoLimit {
    Objects,
    Shapes,
    BadShape,
    Printed,
    Instructions,
    Memory,
    Handles,
    BadHandle,
    NoHandleFunction,
}

/// What a handle edits and where it is drawn, in world space.
#[derive(Clone, Debug, PartialEq)]
pub enum EditorHandleKind {
    /// A point dragged in the plane facing the camera.
    Position { point: [f64; 3] },
    /// A value along a line: the grip sits at `origin + axis * value`.
    /// `axis` has length 1.
    Slider {
        origin: [f64; 3],
        axis: [f64; 3],
        value: f64,
    },
    /// A radius about `center`, dragged from the side facing the camera.
    Radius { center: [f64; 3], radius: f64 },
}

/// One handle a pass drew for one object.
#[derive(Clone, Debug, PartialEq)]
pub struct EditorGizmoHandle {
    /// The object the `draw` call was for.
    pub object: String,
    /// The id the script gave the handle; `on_handle` receives it.
    pub id: String,
    pub kind: EditorHandleKind,
}

/// The value a dragged handle gives `on_handle`.
#[derive(Clone, Debug, PartialEq)]
pub enum EditorHandleValue {
    Number(f64),
    Point([f64; 3]),
}

/// How much one pass may still draw.
#[derive(Clone, Copy, Debug)]
pub struct EditorGizmoRoom {
    pub shapes: usize,
    pub handles: usize,
}

/// The result of one script's pass.
#[derive(Debug, Default)]
pub struct EditorGizmoPass {
    pub shapes: Vec<DebugShape>,
    pub handles: Vec<EditorGizmoHandle>,
    pub printed: Vec<String>,
    /// At most one of each kind.
    pub warnings: Vec<(EditorGizmoLimit, String)>,
    /// The script failed: its gizmos stay off until its file changes.
    pub error: Option<String>,
}

fn limits() -> Limits {
    Limits {
        binding_instructions: INSTRUCTIONS,
        tick_instructions: INSTRUCTIONS,
        memory_bytes: MEMORY_BYTES,
        ..Limits::default()
    }
}

/// Why a read-only pass stopped before its function returned.
pub(crate) enum ReadOnlyStop {
    /// It ran out of its instruction budget.
    Instructions,
    /// It ran out of memory.
    Memory,
    /// It failed: the message without Lua's traceback.
    Error(String),
}

/// The instruction budget of one read-only pass.
pub(crate) const READ_ONLY_INSTRUCTIONS: u64 = INSTRUCTIONS;

/// The sandbox every editor-script function that runs while the editor
/// draws shares: gizmos and drawings. It is the gameplay sandbox with
/// `print` only (16 lines of 4 KiB a pass, then one `Printed` warning), no
/// `editor` table, 1,000,000 instructions and 16 MiB. `source` is
/// evaluated, its declaration checked, and `body` gets the returned table.
pub(crate) fn read_only<'env>(
    chunk: &str,
    source: &str,
    printed: &'env RefCell<Vec<String>>,
    warn: &'env dyn Fn(EditorGizmoLimit, String),
    body: impl for<'scope> FnOnce(
        &'scope mlua::Scope<'scope, 'env>,
        &mlua::Lua,
        &mlua::Table,
    ) -> mlua::Result<()>,
) -> Result<(), ReadOnlyStop> {
    let mut engine = Engine::new(limits()).map_err(|error| ReadOnlyStop::Error(error.message))?;
    engine
        .begin()
        .map_err(|error| ReadOnlyStop::Error(error.message))?;
    let main = engine
        .compile_lua(chunk, source)
        .map_err(|error| ReadOnlyStop::Error(short(&error.message)))?;
    let lua = &engine.lua;
    let result = lua.scope(|scope| {
        let environment = engine.component_cache.new_environment(lua)?;
        let lines = Cell::new(0usize);
        environment.raw_set(
            "print",
            scope.create_function(move |_, values: MultiValue| {
                let count = lines.get() + 1;
                lines.set(count);
                if count > MAX_PRINT_LINES {
                    warn(
                        EditorGizmoLimit::Printed,
                        format!("printed more than {MAX_PRINT_LINES} lines; the rest are dropped"),
                    );
                    return Ok(());
                }
                let line = values
                    .iter()
                    .map(Value::to_string)
                    .collect::<mlua::Result<Vec<_>>>()?
                    .join("\t");
                printed.borrow_mut().push(truncate(line, MAX_PRINT_BYTES));
                Ok(())
            })?,
        )?;
        main.set_environment(environment)?;
        let module = main.call::<Value>(())?;
        declaration(module.clone())?;
        let Value::Table(module) = module else {
            unreachable!("declaration accepts only a table");
        };
        body(scope, lua, &module)
    });
    result.map_err(|error| {
        let diagnostic = engine.error(error, Phase::Module, DiagnosticCode::Runtime);
        match diagnostic.code {
            DiagnosticCode::InstructionLimit => ReadOnlyStop::Instructions,
            DiagnosticCode::MemoryLimit => ReadOnlyStop::Memory,
            _ => ReadOnlyStop::Error(short(&diagnostic.message)),
        }
    })
}

/// Evaluate `source` and call its `gizmos.draw` for each of `objects`,
/// keeping at most `room` shapes and handles. `chunk` names the file in
/// messages.
pub fn draw_editor_gizmos(
    chunk: &str,
    source: &str,
    objects: &[EditorGizmoObject],
    room: EditorGizmoRoom,
) -> EditorGizmoPass {
    let mut pass = EditorGizmoPass::default();
    let warnings = RefCell::new(Vec::new());
    let warn = |kind: EditorGizmoLimit, message: String| {
        let mut warnings = warnings.borrow_mut();
        if !warnings.iter().any(|(seen, _)| *seen == kind) {
            warnings.push((kind, message));
        }
    };
    let objects = if objects.len() > MAX_GIZMO_OBJECTS {
        warn(
            EditorGizmoLimit::Objects,
            format!("gizmos are drawn for the first {MAX_GIZMO_OBJECTS} objects only"),
        );
        &objects[..MAX_GIZMO_OBJECTS]
    } else {
        objects
    };
    let shapes = RefCell::new(Vec::new());
    let handles = RefCell::new(Vec::<EditorGizmoHandle>::new());
    let printed = RefCell::new(Vec::new());
    let current = RefCell::new(String::new());
    let (warn, shapes_ref) = (&warn, &shapes);
    let (handles_ref, current_ref) = (&handles, &current);
    let result = read_only(chunk, source, &printed, warn, |scope, lua, module| {
        let Value::Table(gizmos) = module.raw_get::<Value>("gizmos")? else {
            return Err(mlua::Error::runtime(
                "this script no longer declares gizmos",
            ));
        };
        let Value::Function(draw_function) = gizmos.raw_get::<Value>("draw")? else {
            return Err(mlua::Error::runtime(
                "gizmos.draw needs a function such as function(draw, object) ... end",
            ));
        };
        let draw = lua.create_table_with_capacity(0, Call::ALL.len())?;
        for call in Call::ALL {
            draw.raw_set(
                call.name(),
                scope.create_function(move |_, (a, b, options): (Value, Value, Value)| {
                    match shape(call, &a, &b, &options) {
                        Ok(staged) => {
                            let mut shapes = shapes_ref.borrow_mut();
                            if shapes.len() < room.shapes {
                                shapes.push(staged.shape);
                            } else {
                                warn(
                                    EditorGizmoLimit::Shapes,
                                    format!(
                                        "Scene view gizmos stop at {MAX_GIZMO_SHAPES} shapes; \
                                         further shapes are not drawn"
                                    ),
                                );
                            }
                        }
                        Err(problem) => warn(
                            EditorGizmoLimit::BadShape,
                            format!(
                                "draw.{}: {problem}. The shape is not drawn, and later bad \
                                 shapes are skipped without a message",
                                call.name()
                            ),
                        ),
                    }
                    Ok(())
                })?,
            )?;
        }
        let handled = matches!(gizmos.raw_get::<Value>("on_handle")?, Value::Function(_));
        for kind in HandleCall::ALL {
            draw.raw_set(
                kind.name(),
                scope.create_function(move |_, (id, a, b, c): (Value, Value, Value, Value)| {
                    if !handled {
                        warn(
                            EditorGizmoLimit::NoHandleFunction,
                            format!(
                                "draw.{} needs gizmos.on_handle = function(editor, object, id, \
                                 value) ... end; the handles are not drawn",
                                kind.name()
                            ),
                        );
                        return Ok(());
                    }
                    let handle = match kind.read(&id, &a, &b, &c) {
                        Ok((id, kind)) => EditorGizmoHandle {
                            object: current_ref.borrow().clone(),
                            id,
                            kind,
                        },
                        Err(problem) => {
                            warn(
                                EditorGizmoLimit::BadHandle,
                                format!(
                                    "draw.{}: {problem}. The handle is not drawn, and later bad \
                                     handles are skipped without a message",
                                    kind.name()
                                ),
                            );
                            return Ok(());
                        }
                    };
                    let mut handles = handles_ref.borrow_mut();
                    if handles
                        .iter()
                        .any(|seen| seen.object == handle.object && seen.id == handle.id)
                    {
                        warn(
                            EditorGizmoLimit::BadHandle,
                            format!(
                                "draw.{}: the id {:?} is used twice for one object; the second \
                                 is not drawn",
                                kind.name(),
                                handle.id
                            ),
                        );
                    } else if handles.len() < room.handles {
                        handles.push(handle);
                    } else {
                        warn(
                            EditorGizmoLimit::Handles,
                            format!(
                                "Scene view gizmos stop at {MAX_GIZMO_HANDLES} handles; further \
                                 handles are not drawn"
                            ),
                        );
                    }
                    Ok(())
                })?,
            )?;
        }
        for object in objects {
            current_ref.borrow_mut().clone_from(&object.id);
            draw_function.call::<()>((draw.clone(), object_table(lua, object)?))?;
        }
        Ok(())
    });
    match result {
        Ok(()) => {}
        Err(ReadOnlyStop::Instructions) => warn(
            EditorGizmoLimit::Instructions,
            format!("gizmos stopped after {INSTRUCTIONS} instructions; later shapes are not drawn"),
        ),
        Err(ReadOnlyStop::Memory) => warn(
            EditorGizmoLimit::Memory,
            "gizmos stopped at 16 MiB of memory; later shapes are not drawn".into(),
        ),
        Err(ReadOnlyStop::Error(error)) => pass.error = Some(error),
    }
    if pass.error.is_none() {
        pass.shapes = shapes.into_inner();
        pass.handles = handles.into_inner();
    }
    pass.printed = printed.into_inner();
    pass.warnings = warnings.into_inner();
    pass
}

/// The three handle calls on `draw`.
#[derive(Clone, Copy)]
enum HandleCall {
    Position,
    Slider,
    Radius,
}

impl HandleCall {
    const ALL: [Self; 3] = [Self::Position, Self::Slider, Self::Radius];

    fn name(self) -> &'static str {
        match self {
            Self::Position => "handle_position",
            Self::Slider => "handle_slider",
            Self::Radius => "handle_radius",
        }
    }

    /// The handle's id and what it edits, or what is wrong with the values.
    fn read(
        self,
        id: &Value,
        a: &Value,
        b: &Value,
        c: &Value,
    ) -> Result<(String, EditorHandleKind), String> {
        let id = match id {
            Value::String(id) => id.to_str().map(|id| id.to_owned()).unwrap_or_default(),
            _ => String::new(),
        };
        if id.is_empty() || id.len() > MAX_HANDLE_ID_BYTES || id.chars().any(char::is_control) {
            return Err(format!(
                "the id is not a text of 1 to {MAX_HANDLE_ID_BYTES} bytes"
            ));
        }
        let at = |value: &Value, what: &str| point(value, what).map(|p| p.map(f64::from));
        let kind = match self {
            Self::Position => EditorHandleKind::Position {
                point: at(a, "the point")?,
            },
            Self::Slider => {
                let axis = glam::DVec3::from_array(at(b, "the axis")?)
                    .try_normalize()
                    .ok_or("the axis has no length")?;
                EditorHandleKind::Slider {
                    origin: at(a, "the origin")?,
                    axis: axis.to_array(),
                    value: finite(c, "the value")?,
                }
            }
            Self::Radius => {
                let radius = finite(b, "the radius")?;
                if radius < 0.0 {
                    return Err("the radius is negative".into());
                }
                EditorHandleKind::Radius {
                    center: at(a, "the centre")?,
                    radius,
                }
            }
        };
        Ok((id, kind))
    }
}

/// A finite number within the coordinate range `host.debug` accepts.
fn finite(value: &Value, what: &str) -> Result<f64, String> {
    let number = number(value).ok_or_else(|| format!("{what} is not a number"))?;
    if !number.is_finite() || number.abs() > 1_000_000.0 {
        return Err(format!(
            "{what} is not a number between -1000000 and 1000000"
        ));
    }
    Ok(number)
}

pub(crate) fn object_table(
    lua: &mlua::Lua,
    object: &EditorGizmoObject,
) -> mlua::Result<mlua::Table> {
    let table = lua.create_table_with_capacity(0, 8)?;
    table.raw_set("id", object.id.as_str())?;
    table.raw_set("name", object.name.as_str())?;
    table.raw_set("component", object.component.as_str())?;
    table.raw_set("selected", object.selected)?;
    table.raw_set("position", lua.create_sequence_from(object.position)?)?;
    table.raw_set("rotation", lua.create_sequence_from(object.rotation)?)?;
    table.raw_set("scale", lua.create_sequence_from(object.scale)?)?;
    let properties = lua.create_table_with_capacity(0, object.properties.len())?;
    for (name, value) in &object.properties {
        properties.raw_set(name.as_str(), argument_value(lua, value)?)?;
    }
    table.raw_set("properties", properties)?;
    Ok(table)
}

#[cfg(test)]
#[path = "editor_gizmos_tests.rs"]
mod tests;
