use super::*;
use crate::{inspect_editor_script, EditorScriptDrawing};

const SIZE: [f32; 2] = [300.0, 120.0];

fn panel(draw: &str) -> String {
    format!(
        r#"return {{ name = "Chart", panel = {{ buttons = {{ "Refresh" }}, height = 120,
            draw = function(canvas, context) {draw} end }}, run = function() end }}"#
    )
}

fn context() -> EditorPanelDrawContext {
    EditorPanelDrawContext {
        arguments: vec![("count".into(), PropertyValue::Number(3.0))],
        selection: vec![("crate-1".into(), "Crate".into())],
        report: vec![
            EditorScriptReportLine {
                text: "Objects checked".into(),
                kind: EditorScriptReportKind::Row { value: "42".into() },
                ..Default::default()
            },
            EditorScriptReportLine {
                text: "Done".into(),
                kind: EditorScriptReportKind::Progress { fraction: 0.5 },
                ..Default::default()
            },
            EditorScriptReportLine {
                object: Some("crate-1".into()),
                text: "Crate".into(),
                ..Default::default()
            },
        ],
    }
}

fn draw_panel(draw: &str) -> EditorDrawingPass {
    draw_editor_panel("Editor/chart.lua", &panel(draw), SIZE, &context())
}

#[test]
fn a_panel_and_an_inspector_declare_a_drawing_and_its_height() {
    let declaration = inspect_editor_script("Editor/chart.lua", &panel("")).unwrap();
    assert_eq!(
        declaration.panel_draw,
        Some(EditorScriptDrawing { height: 120.0 })
    );
    assert!(
        declaration.warnings.is_empty(),
        "{:?}",
        declaration.warnings
    );

    // An Inspector drawing needs no buttons and no run, and is not a command.
    let only_draw = r#"return { name = "Path", inspector = { script = "drone.lua",
        draw = function(canvas, object, properties) end } }"#;
    let declaration = inspect_editor_script("Editor/path.lua", only_draw).unwrap();
    assert_eq!(
        declaration.inspector_draw,
        Some(EditorScriptDrawing {
            height: DEFAULT_CANVAS_HEIGHT
        })
    );
    assert!(declaration.inspector.as_ref().unwrap().buttons.is_empty());
    assert!(!declaration.runs && !declaration.in_tools());

    // A height outside 16 to 240 is fitted, and a draw that is not a
    // function is ignored, each with one warning; the script still loads.
    let source = r#"return { name = "Tall", run = function() end,
        panel = { buttons = { "Go" }, draw = function() end, height = 900 },
        inspector = { script = "a.lua", buttons = { "Open" }, draw = 5 } }"#;
    let declaration = inspect_editor_script("Editor/tall.lua", source).unwrap();
    assert_eq!(
        declaration.panel_draw,
        Some(EditorScriptDrawing {
            height: MAX_CANVAS_HEIGHT
        })
    );
    assert_eq!(declaration.inspector_draw, None);
    assert_eq!(declaration.warnings.len(), 2, "{:?}", declaration.warnings);
    assert!(declaration.warnings[0].starts_with("inspector.draw needs a function"));
    assert!(declaration.warnings[1].starts_with("panel.height is 16 to 240 points"));

    // A panel still needs buttons and run; an Inspector without buttons
    // still needs a draw function.
    for source in [
        r#"return { name = "P", panel = { draw = function() end }, run = function() end }"#,
        r#"return { name = "P", panel = { buttons = { "Go" }, draw = function() end } }"#,
        r#"return { name = "I", inspector = { script = "a.lua" }, run = function() end }"#,
    ] {
        assert!(
            inspect_editor_script("Editor/p.lua", source).is_err(),
            "{source}"
        );
    }
}

#[test]
fn a_panel_draws_lines_rectangles_circles_and_text_from_its_context() {
    let result = draw_panel(
        r#"
        assert(canvas.width == 300 and canvas.height == 120)
        assert(context.arguments.count == 3)
        assert(context.selection[1].id == "crate-1" and context.selection[1].name == "Crate")
        local row = context.report[1]
        assert(row.kind == "row" and row.text == "Objects checked" and row.value == "42")
        assert(context.report[2].kind == "progress" and context.report[2].value == 0.5)
        assert(context.report[3].object == "crate-1")
        canvas.rect(10, 20, tonumber(row.value), 30, { fill = true })
        canvas.rect(0, 0, 50, 50, { color = "weak", width = 2 })
        canvas.line(-10, 5, 900, 5, { color = { 1, 0, 0 } })
        canvas.circle(150, 60, 500, { fill = true, color = { 0, 0, 1, 0.5 } })
        canvas.text(150, 110, "Objects\nchecked", { align = "center", size = 99 })
        "#,
    );
    assert_eq!(result.error, None);
    assert!(result.warnings.is_empty(), "{:?}", result.warnings);
    let drawing = result.drawing.unwrap();
    assert_eq!((drawing.width, drawing.height), (300.0, 120.0));
    assert_eq!(
        drawing.shapes,
        [
            CanvasShape::Rect {
                min: [10.0, 20.0],
                max: [52.0, 50.0],
                fill: true,
                width: 1.0,
                color: CanvasColor::Accent,
            },
            CanvasShape::Rect {
                min: [0.0, 0.0],
                max: [50.0, 50.0],
                fill: false,
                width: 2.0,
                color: CanvasColor::Weak,
            },
            // Coordinates are clamped to the box.
            CanvasShape::Line {
                from: [0.0, 5.0],
                to: [300.0, 5.0],
                width: 1.0,
                color: CanvasColor::Rgba([255, 0, 0, 255]),
            },
            CanvasShape::Circle {
                center: [150.0, 60.0],
                radius: 300.0,
                fill: true,
                width: 1.0,
                color: CanvasColor::Rgba([0, 0, 255, 128]),
            },
            // Text is one inert line.
            CanvasShape::Text {
                at: [150.0, 110.0],
                text: "Objects checked".into(),
                size: 32.0,
                align: CanvasAlign::Center,
                color: CanvasColor::Text,
            },
        ]
    );
    assert_eq!(drawing.texts().collect::<Vec<_>>(), ["Objects checked"]);
}

#[test]
fn an_inspector_drawing_reads_its_object_and_properties() {
    let source = r#"return { name = "Path", inspector = { script = "drone.lua",
        draw = function(canvas, object, properties)
            assert(object.id == "walker" and object.name == "Walker")
            assert(object.component == "script-1" and object.properties.distance == 4)
            canvas.line(0, 10, properties.distance * 10, 10)
            canvas.text(0, 0, properties.mode)
        end } }"#;
    let object = EditorInspectorDrawObject {
        id: "walker".into(),
        name: "Walker".into(),
        component: "script-1".into(),
        properties: vec![
            ("distance".into(), PropertyValue::Number(4.0)),
            ("mode".into(), PropertyValue::Text("walk".into())),
        ],
    };
    let result = draw_editor_inspector("Editor/path.lua", source, [200.0, 40.0], &object);
    assert_eq!(result.error, None);
    let drawing = result.drawing.unwrap();
    assert_eq!(drawing.shapes.len(), 2);
    assert!(matches!(
        drawing.shapes[0],
        CanvasShape::Line {
            to: [40.0, 10.0],
            ..
        }
    ));
    assert_eq!(drawing.texts().collect::<Vec<_>>(), ["walk"]);
}

#[test]
fn a_drawing_keeps_1024_shapes_and_cuts_long_text_with_one_warning_each() {
    let result = draw_panel(
        r#"
        for n = 1, 1025 do canvas.line(0, n / 10, 1, 0) end
        canvas.text(0, 0, ("é"):rep(200))
        canvas.line(0, 0, "far", 1)
        canvas.line(0, 0, 0 / 0, 1)
        canvas.rect(0, 0, 1, 1, { color = "pink" })
        "#,
    );
    assert_eq!(result.error, None);
    let drawing = result.drawing.unwrap();
    assert_eq!(drawing.shapes.len(), MAX_CANVAS_SHAPES);
    let last = (1024.0f64 / 10.0) as f32;
    assert!(
        matches!(drawing.shapes[1023], CanvasShape::Line { from: [0.0, y], .. } if y == last),
        "the 1,025th shape is the one dropped: {:?}",
        drawing.shapes[1023]
    );
    let kinds: Vec<_> = result.warnings.iter().map(|(kind, _)| *kind).collect();
    assert_eq!(
        kinds,
        [EditorGizmoLimit::Shapes, EditorGizmoLimit::BadShape],
        "one warning per kind: {:?}",
        result.warnings
    );
    assert!(result.warnings[0].1.contains("1024 shapes"));
    assert!(result.warnings[1]
        .1
        .starts_with("canvas.line: x2 is not a number"));

    // 256 bytes at most, on a character boundary.
    let result = draw_panel(r#"canvas.text(0, 0, ("é"):rep(200))"#);
    let drawing = result.drawing.unwrap();
    let text = drawing.texts().next().unwrap();
    assert!(
        text.len() <= MAX_CANVAS_TEXT_BYTES + "…".len(),
        "{}",
        text.len()
    );
    assert!(text.ends_with('…'));
}

#[test]
fn a_draw_function_cannot_change_the_scene_and_stops_at_the_gizmo_budget() {
    // No editor table, host, files or loading code.
    let result = draw_panel(
        r#"assert(editor == nil and host == nil and io == nil and os == nil
            and require == nil and load == nil and debug == nil)
        canvas.text(0, 0, "sandboxed")"#,
    );
    assert_eq!(result.error, None);
    let result = draw_panel(r#"editor.call("scene_delete", { object_id = "crate-1" })"#);
    assert!(result.drawing.is_none());
    let error = result.error.unwrap();
    assert!(error.contains("editor"), "{error}");

    // An endless loop ends at 1,000,000 instructions as a failed pass.
    let started = std::time::Instant::now();
    let result = draw_panel(r#"canvas.text(0, 0, "before") while true do end"#);
    assert!(result.drawing.is_none(), "a stopped drawing is not kept");
    assert_eq!(
        result.error.as_deref(),
        Some("panel.draw stopped after 1000000 instructions")
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(5));

    let result = draw_panel(r#"local t = {} for n = 1, 64 do t[n] = ("x"):rep(1048576 + n) end"#);
    assert_eq!(
        result.error.as_deref(),
        Some("panel.draw stopped at 16 MiB of memory")
    );

    // print reaches the Console, at most 16 lines.
    let result = draw_panel(r#"for n = 1, 20 do print("line", n) end"#);
    assert_eq!(result.printed.len(), 16);
    assert_eq!(result.printed[0], "line\t1");
    assert_eq!(result.warnings[0].0, EditorGizmoLimit::Printed);
}
