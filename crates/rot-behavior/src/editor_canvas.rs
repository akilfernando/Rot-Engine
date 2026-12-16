//! Drawings from editor scripts: `panel.draw(canvas, context)` draws in the
//! Script Panels pane and `inspector.draw(canvas, object, properties)` at
//! the end of a Script's Inspector section. Calls to `canvas.line`,
//! `canvas.rect`, `canvas.circle` and `canvas.text` become a draw list of
//! plain data the editor paints in a box `canvas.width` by `canvas.height`
//! points, with the origin at its top left and y down.
//!
//! The functions run in the sandbox gizmos use (`editor_gizmos::read_only`):
//! no `editor` table, so they cannot change the scene, the selection, the
//! project or a file, and they share the gizmos' budget of 1,000,000
//! instructions and 16 MiB. Coordinates are clamped to the box, a string to
//! 256 bytes on one line, and a pass keeps at most 1,024 shapes. Running out
//! of the budget fails the pass like an error does: the editor keeps the
//! last drawing that finished and shows why under it.
use std::cell::RefCell;

use mlua::{Table, Value};
use rot_scene::PropertyValue;

use crate::editor_gizmos::{read_only, ReadOnlyStop, READ_ONLY_INSTRUCTIONS};
use crate::editor_script::{argument_value, truncate, EditorScriptReportKind};
use crate::lua_debug_draw::number;
use crate::{EditorGizmoLimit, EditorScriptReportLine};

/// Most shapes one drawing keeps.
pub const MAX_CANVAS_SHAPES: usize = 1_024;
/// Most bytes in one text.
pub const MAX_CANVAS_TEXT_BYTES: usize = 256;
/// The tallest box a script can ask for, in points.
pub const MAX_CANVAS_HEIGHT: f32 = 240.0;
/// The shortest box a script can ask for, in points.
pub const MIN_CANVAS_HEIGHT: f32 = 16.0;
/// The box's height when the script gives none.
pub const DEFAULT_CANVAS_HEIGHT: f32 = 120.0;
const MAX_LINE_WIDTH: f32 = 8.0;
const MIN_TEXT_SIZE: f32 = 8.0;
const MAX_TEXT_SIZE: f32 = 32.0;
const DEFAULT_TEXT_SIZE: f32 = 13.0;

/// A colour the script names, or one from the editor's theme, which the
/// editor resolves so the drawing reads in every appearance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CanvasColor {
    /// The theme's text colour: the default for lines, outlines and text.
    Text,
    /// The theme's secondary text colour.
    Weak,
    /// The theme's accent: the default for filled shapes.
    Accent,
    Success,
    Warning,
    Error,
    /// `{ r, g, b [, a] }` from 0 to 1.
    Rgba([u8; 4]),
}

/// How a text sits on its point.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum CanvasAlign {
    /// The point is the text's left end.
    #[default]
    Left,
    Center,
    Right,
}

/// One shape, in points from the box's top left.
#[derive(Clone, Debug, PartialEq)]
pub enum CanvasShape {
    Line {
        from: [f32; 2],
        to: [f32; 2],
        width: f32,
        color: CanvasColor,
    },
    Rect {
        min: [f32; 2],
        max: [f32; 2],
        /// Filled; otherwise outlined `width` points thick.
        fill: bool,
        width: f32,
        color: CanvasColor,
    },
    Circle {
        center: [f32; 2],
        radius: f32,
        fill: bool,
        width: f32,
        color: CanvasColor,
    },
    /// Plain text on one line, never markup or a link. The point is the
    /// text's vertical middle.
    Text {
        at: [f32; 2],
        text: String,
        size: f32,
        align: CanvasAlign,
        color: CanvasColor,
    },
}

/// What one pass drew: data only.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EditorDrawing {
    pub width: f32,
    pub height: f32,
    pub shapes: Vec<CanvasShape>,
}

impl EditorDrawing {
    /// The texts it draws, in order, for a screen reader's description.
    pub fn texts(&self) -> impl Iterator<Item = &str> {
        self.shapes.iter().filter_map(|shape| match shape {
            CanvasShape::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
    }
}

/// The result of one `draw` call.
#[derive(Debug, Default)]
pub struct EditorDrawingPass {
    /// The drawing, unless the pass failed.
    pub drawing: Option<EditorDrawing>,
    pub printed: Vec<String>,
    /// At most one of each kind: `Shapes`, `BadShape` and `Printed`.
    pub warnings: Vec<(EditorGizmoLimit, String)>,
    /// Why the pass failed, the budget included. The editor keeps the last
    /// drawing that finished.
    pub error: Option<String>,
}

/// What `context` holds for one call of `panel.draw`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EditorPanelDrawContext {
    /// The values in the panel's fields.
    pub arguments: Vec<(String, PropertyValue)>,
    /// The selected objects' ids and names, the active object first.
    pub selection: Vec<(String, String)>,
    /// The last successful run's report.
    pub report: Vec<EditorScriptReportLine>,
}

/// What `object` and `properties` hold for one call of `inspector.draw`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EditorInspectorDrawObject {
    pub id: String,
    pub name: String,
    /// The id of the Script component whose section draws it.
    pub component: String,
    /// The Script's values over its declared defaults.
    pub properties: Vec<(String, PropertyValue)>,
}

/// Call `panel.draw(canvas, context)` of `source` in a box `size` points.
/// `chunk` names the file in messages.
pub fn draw_editor_panel(
    chunk: &str,
    source: &str,
    size: [f32; 2],
    context: &EditorPanelDrawContext,
) -> EditorDrawingPass {
    draw(chunk, source, "panel", size, |lua, function, canvas| {
        let table = lua.create_table_with_capacity(0, 3)?;
        let arguments = lua.create_table_with_capacity(0, context.arguments.len())?;
        for (name, value) in &context.arguments {
            arguments.raw_set(name.as_str(), argument_value(lua, value)?)?;
        }
        table.raw_set("arguments", arguments)?;
        let selection = lua.create_table_with_capacity(context.selection.len(), 0)?;
        for (index, (id, name)) in context.selection.iter().enumerate() {
            let object = lua.create_table_with_capacity(0, 2)?;
            object.raw_set("id", id.as_str())?;
            object.raw_set("name", name.as_str())?;
            selection.raw_set(index + 1, object)?;
        }
        table.raw_set("selection", selection)?;
        let report = lua.create_table_with_capacity(context.report.len(), 0)?;
        for (index, line) in context.report.iter().enumerate() {
            report.raw_set(index + 1, report_line(lua, line)?)?;
        }
        table.raw_set("report", report)?;
        function.call::<()>((canvas, table))
    })
}

/// Call `inspector.draw(canvas, object, properties)` of `source` in a box
/// `size` points.
pub fn draw_editor_inspector(
    chunk: &str,
    source: &str,
    size: [f32; 2],
    object: &EditorInspectorDrawObject,
) -> EditorDrawingPass {
    draw(chunk, source, "inspector", size, |lua, function, canvas| {
        let table = lua.create_table_with_capacity(0, 4)?;
        table.raw_set("id", object.id.as_str())?;
        table.raw_set("name", object.name.as_str())?;
        table.raw_set("component", object.component.as_str())?;
        let properties = lua.create_table_with_capacity(0, object.properties.len())?;
        for (name, value) in &object.properties {
            properties.raw_set(name.as_str(), argument_value(lua, value)?)?;
        }
        table.raw_set("properties", properties.clone())?;
        function.call::<()>((canvas, table, properties))
    })
}

/// One report line as `{ kind, text, value, object }`.
fn report_line(lua: &mlua::Lua, line: &EditorScriptReportLine) -> mlua::Result<Table> {
    let table = lua.create_table_with_capacity(0, 4)?;
    let kind = match &line.kind {
        EditorScriptReportKind::Text => "text",
        EditorScriptReportKind::Heading => "heading",
        EditorScriptReportKind::Row { value } => {
            table.raw_set("value", value.as_str())?;
            "row"
        }
        EditorScriptReportKind::Separator => "separator",
        EditorScriptReportKind::Progress { fraction } => {
            table.raw_set("value", *fraction)?;
            "progress"
        }
    };
    table.raw_set("kind", kind)?;
    table.raw_set("text", line.text.as_str())?;
    table.raw_set("object", line.object.as_deref())?;
    Ok(table)
}

/// The four calls on `canvas`.
#[derive(Clone, Copy)]
enum Call {
    Line,
    Rect,
    Circle,
    Text,
}

impl Call {
    const ALL: [Self; 4] = [Self::Line, Self::Rect, Self::Circle, Self::Text];

    fn name(self) -> &'static str {
        match self {
            Self::Line => "line",
            Self::Rect => "rect",
            Self::Circle => "circle",
            Self::Text => "text",
        }
    }
}

fn draw(
    chunk: &str,
    source: &str,
    place: &'static str,
    size: [f32; 2],
    call: impl FnOnce(&mlua::Lua, mlua::Function, Table) -> mlua::Result<()>,
) -> EditorDrawingPass {
    let [width, height] = size.map(|side| if side.is_finite() { side.max(0.0) } else { 0.0 });
    let mut pass = EditorDrawingPass::default();
    let warnings = RefCell::new(Vec::new());
    let warn = |kind: EditorGizmoLimit, message: String| {
        let mut warnings = warnings.borrow_mut();
        if !warnings.iter().any(|(seen, _)| *seen == kind) {
            warnings.push((kind, message));
        }
    };
    let shapes = RefCell::new(Vec::new());
    let printed = RefCell::new(Vec::new());
    let (warn, shapes_ref) = (&warn, &shapes);
    let result = read_only(chunk, source, &printed, warn, |scope, lua, module| {
        let Value::Table(declared) = module.raw_get::<Value>(place)? else {
            return Err(mlua::Error::runtime(format!(
                "this script no longer declares {place}"
            )));
        };
        let Value::Function(function) = declared.raw_get::<Value>("draw")? else {
            return Err(mlua::Error::runtime(format!(
                "{place}.draw needs a function such as function(canvas, ...) ... end"
            )));
        };
        let canvas = lua.create_table_with_capacity(0, Call::ALL.len() + 2)?;
        canvas.raw_set("width", width)?;
        canvas.raw_set("height", height)?;
        for kind in Call::ALL {
            canvas.raw_set(
                kind.name(),
                scope.create_function(move |_, values: mlua::Variadic<Value>| {
                    match shape(kind, &values, [width, height]) {
                        Ok(shape) => {
                            let mut shapes = shapes_ref.borrow_mut();
                            if shapes.len() < MAX_CANVAS_SHAPES {
                                shapes.push(shape);
                            } else {
                                warn(
                                    EditorGizmoLimit::Shapes,
                                    format!(
                                        "a drawing keeps {MAX_CANVAS_SHAPES} shapes; \
                                         further shapes are not drawn"
                                    ),
                                );
                            }
                        }
                        Err(problem) => warn(
                            EditorGizmoLimit::BadShape,
                            format!(
                                "canvas.{}: {problem}. The shape is not drawn, and later bad \
                                 shapes are skipped without a message",
                                kind.name()
                            ),
                        ),
                    }
                    Ok(())
                })?,
            )?;
        }
        call(lua, function, canvas)
    });
    match result {
        Ok(()) => {
            pass.drawing = Some(EditorDrawing {
                width,
                height,
                shapes: shapes.into_inner(),
            });
        }
        Err(ReadOnlyStop::Instructions) => {
            pass.error = Some(format!(
                "{place}.draw stopped after {READ_ONLY_INSTRUCTIONS} instructions"
            ));
        }
        Err(ReadOnlyStop::Memory) => {
            pass.error = Some(format!("{place}.draw stopped at 16 MiB of memory"));
        }
        Err(ReadOnlyStop::Error(error)) => pass.error = Some(error),
    }
    pass.printed = printed.into_inner();
    pass.warnings = warnings.into_inner();
    pass
}

/// The shape a call describes, inside a box `size` points.
fn shape(call: Call, values: &[Value], size: [f32; 2]) -> Result<CanvasShape, String> {
    let at = |index: usize, what: &str| -> Result<f32, String> {
        let value = values
            .get(index)
            .and_then(number)
            .filter(|value| value.is_finite());
        value
            .map(|value| value as f32)
            .ok_or_else(|| format!("{what} is not a number"))
    };
    let clamp = |point: [f32; 2]| [point[0].clamp(0.0, size[0]), point[1].clamp(0.0, size[1])];
    match call {
        Call::Line => {
            let from = clamp([at(0, "x1")?, at(1, "y1")?]);
            let to = clamp([at(2, "x2")?, at(3, "y2")?]);
            let options = Options::read(values.get(4))?;
            Ok(CanvasShape::Line {
                from,
                to,
                width: options.width,
                color: options.color.unwrap_or(CanvasColor::Text),
            })
        }
        Call::Rect => {
            let (x, y) = (at(0, "x")?, at(1, "y")?);
            let (w, h) = (at(2, "the width")?, at(3, "the height")?);
            let a = clamp([x, y]);
            let b = clamp([x + w, y + h]);
            let options = Options::read(values.get(4))?;
            Ok(CanvasShape::Rect {
                min: [a[0].min(b[0]), a[1].min(b[1])],
                max: [a[0].max(b[0]), a[1].max(b[1])],
                fill: options.fill,
                width: options.width,
                color: options.color.unwrap_or(if options.fill {
                    CanvasColor::Accent
                } else {
                    CanvasColor::Text
                }),
            })
        }
        Call::Circle => {
            let center = clamp([at(0, "x")?, at(1, "y")?]);
            let radius = at(2, "the radius")?.clamp(0.0, size[0].max(size[1]));
            let options = Options::read(values.get(3))?;
            Ok(CanvasShape::Circle {
                center,
                radius,
                fill: options.fill,
                width: options.width,
                color: options.color.unwrap_or(if options.fill {
                    CanvasColor::Accent
                } else {
                    CanvasColor::Text
                }),
            })
        }
        Call::Text => {
            let at = clamp([at(0, "x")?, at(1, "y")?]);
            let text = match values.get(2) {
                Some(Value::String(text)) => text.to_string_lossy(),
                Some(Value::Integer(value)) => value.to_string(),
                Some(Value::Number(value)) if value.is_finite() => value.to_string(),
                Some(Value::Boolean(value)) => value.to_string(),
                _ => return Err("the text is not a string".into()),
            };
            // One inert line: control characters become spaces.
            let text: String = text
                .chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .collect();
            let options = Options::read(values.get(3))?;
            Ok(CanvasShape::Text {
                at,
                text: truncate(text, MAX_CANVAS_TEXT_BYTES),
                size: options.size,
                align: options.align,
                color: options.color.unwrap_or(CanvasColor::Text),
            })
        }
    }
}

/// `{ color = ..., fill = true, width = 2, size = 14, align = "center" }`.
struct Options {
    color: Option<CanvasColor>,
    fill: bool,
    width: f32,
    size: f32,
    align: CanvasAlign,
}

impl Options {
    fn read(value: Option<&Value>) -> Result<Self, String> {
        let mut options = Self {
            color: None,
            fill: false,
            width: 1.0,
            size: DEFAULT_TEXT_SIZE,
            align: CanvasAlign::Left,
        };
        let table = match value {
            None | Some(Value::Nil) => return Ok(options),
            Some(Value::Table(table)) => table,
            Some(_) => return Err("the options are not a table".into()),
        };
        let get = |key: &str| table.raw_get::<Value>(key).unwrap_or(Value::Nil);
        options.color = match get("color") {
            Value::Nil => None,
            value => Some(color(&value)?),
        };
        options.fill = match get("fill") {
            Value::Nil => false,
            Value::Boolean(fill) => fill,
            _ => return Err("fill is not true or false".into()),
        };
        if let Some(width) = number(&get("width")) {
            if !width.is_finite() {
                return Err("width is not a finite number".into());
            }
            options.width = (width as f32).clamp(0.0, MAX_LINE_WIDTH);
        }
        if let Some(size) = number(&get("size")) {
            if !size.is_finite() {
                return Err("size is not a finite number".into());
            }
            options.size = (size as f32).clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE);
        }
        options.align = match get("align") {
            Value::Nil => CanvasAlign::Left,
            Value::String(align) => match &*align.to_string_lossy() {
                "left" => CanvasAlign::Left,
                "center" => CanvasAlign::Center,
                "right" => CanvasAlign::Right,
                _ => return Err("align is not \"left\", \"center\" or \"right\"".into()),
            },
            _ => return Err("align is not \"left\", \"center\" or \"right\"".into()),
        };
        Ok(options)
    }
}

/// `{ r, g, b [, a] }` from 0 to 1, or a theme colour by name.
fn color(value: &Value) -> Result<CanvasColor, String> {
    const FORM: &str =
        "color is not {r, g, b} or one of \"text\", \"weak\", \"accent\", \"success\", \"warning\", \"error\"";
    match value {
        Value::String(name) => match &*name.to_string_lossy() {
            "text" => Ok(CanvasColor::Text),
            "weak" => Ok(CanvasColor::Weak),
            "accent" => Ok(CanvasColor::Accent),
            "success" => Ok(CanvasColor::Success),
            "warning" => Ok(CanvasColor::Warning),
            "error" => Ok(CanvasColor::Error),
            _ => Err(FORM.into()),
        },
        Value::Table(rgba) => {
            let length = rgba.raw_len();
            if !(3..=4).contains(&length) {
                return Err(FORM.into());
            }
            let mut color = [255u8; 4];
            for (index, channel) in color.iter_mut().enumerate().take(length) {
                let value = rgba
                    .raw_get::<Value>(index + 1)
                    .ok()
                    .and_then(|value| number(&value))
                    .filter(|value| value.is_finite())
                    .ok_or(FORM)?;
                *channel = (value.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
            Ok(CanvasColor::Rgba(color))
        }
        _ => Err(FORM.into()),
    }
}

#[cfg(test)]
#[path = "editor_canvas_tests.rs"]
mod tests;
