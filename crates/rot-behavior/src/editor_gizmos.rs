//! Gizmos from editor scripts: a file's `gizmos.draw(draw, object)` runs
//! once for each object whose Script uses the named file, and its calls to
//! `draw.line`, `ray`, `box`, `sphere` and `text` become shapes the Scene
//! view paints. The function runs in the gameplay sandbox with `print`
//! only: there is no `editor` table, so it cannot change the scene, the
//! selection or a file. Its values follow `host.debug`'s rules
//! (`lua_debug_draw.rs`); `duration` and `depth_test` are read and ignored.
use std::cell::{Cell, RefCell};

use mlua::{MultiValue, Value};
use rot_scene::debug_draw::DebugShape;
use rot_scene::PropertyValue;

use crate::editor_script::{argument_value, declaration, short, truncate};
use crate::lua_debug_draw::{shape, Call};
use crate::{DiagnosticCode, Engine, Limits, Phase};

/// Most objects one script draws for in a pass.
pub const MAX_GIZMO_OBJECTS: usize = 256;
/// Most shapes one pass draws, for every script together.
pub const MAX_GIZMO_SHAPES: usize = 1_024;
const INSTRUCTIONS: u64 = 1_000_000;
const MEMORY_BYTES: usize = 16 * 1024 * 1024;
const MAX_PRINT_LINES: usize = 16;
const MAX_PRINT_BYTES: usize = 4_096;

/// What `object` holds for one call of `draw`.
#[derive(Clone, Debug, PartialEq)]
pub struct EditorGizmoObject {
    pub id: String,
    pub name: String,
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
}

/// The result of one script's pass.
#[derive(Debug, Default)]
pub struct EditorGizmoPass {
    pub shapes: Vec<DebugShape>,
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

/// Evaluate `source` and call its `gizmos.draw` for each of `objects`,
/// keeping at most `room` shapes. `chunk` names the file in messages.
pub fn draw_editor_gizmos(
    chunk: &str,
    source: &str,
    objects: &[EditorGizmoObject],
    room: usize,
) -> EditorGizmoPass {
    let mut pass = EditorGizmoPass::default();
    let mut engine = match Engine::new(limits()) {
        Ok(engine) => engine,
        Err(error) => {
            pass.error = Some(error.message);
            return pass;
        }
    };
    if let Err(error) = engine.begin() {
        pass.error = Some(error.message);
        return pass;
    }
    let main = match engine.compile_lua(chunk, source) {
        Ok(main) => main,
        Err(error) => {
            pass.error = Some(short(&error.message));
            return pass;
        }
    };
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
    let printed = RefCell::new(Vec::new());
    let lines = Cell::new(0usize);
    let (warn, shapes_ref, printed_ref, lines) = (&warn, &shapes, &printed, &lines);
    let lua = &engine.lua;
    let result = lua.scope(|scope| {
        let environment = engine.component_cache.new_environment(lua)?;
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
                printed_ref
                    .borrow_mut()
                    .push(truncate(line, MAX_PRINT_BYTES));
                Ok(())
            })?,
        )?;
        main.set_environment(environment)?;
        let module = main.call::<Value>(())?;
        declaration(module.clone())?;
        let gizmos = match &module {
            Value::Table(module) => module.raw_get::<Value>("gizmos")?,
            _ => Value::Nil,
        };
        let Value::Table(gizmos) = gizmos else {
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
                            if shapes.len() < room {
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
        for object in objects {
            draw_function.call::<()>((draw.clone(), object_table(lua, object)?))?;
        }
        Ok(())
    });
    if let Err(error) = result {
        let diagnostic = engine.error(error, Phase::Module, DiagnosticCode::Runtime);
        match diagnostic.code {
            DiagnosticCode::InstructionLimit => warn(
                EditorGizmoLimit::Instructions,
                format!(
                    "gizmos stopped after {INSTRUCTIONS} instructions; later shapes are not drawn"
                ),
            ),
            DiagnosticCode::MemoryLimit => warn(
                EditorGizmoLimit::Memory,
                "gizmos stopped at 16 MiB of memory; later shapes are not drawn".into(),
            ),
            _ => pass.error = Some(short(&diagnostic.message)),
        }
    }
    if pass.error.is_none() {
        pass.shapes = shapes.into_inner();
    }
    pass.printed = printed.into_inner();
    pass.warnings = warnings.into_inner();
    pass
}

fn object_table(lua: &mlua::Lua, object: &EditorGizmoObject) -> mlua::Result<mlua::Table> {
    let table = lua.create_table_with_capacity(0, 7)?;
    table.raw_set("id", object.id.as_str())?;
    table.raw_set("name", object.name.as_str())?;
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
