use super::*;
use crate::{inspect_editor_script, EditorScriptGizmos};
use rot_scene::debug_draw::DebugShapeKind;

fn object(id: &str, selected: bool) -> EditorGizmoObject {
    EditorGizmoObject {
        id: id.into(),
        name: format!("Object {id}"),
        component: "door-script".into(),
        selected,
        position: [1.0, 2.0, 3.0],
        rotation: [0.0, 0.5, 0.0],
        scale: [1.0, 1.0, 2.0],
        properties: vec![
            ("reach".into(), PropertyValue::Number(4.0)),
            ("target".into(), PropertyValue::Vec3([0.0, 1.0, 0.0])),
        ],
    }
}

fn pass(source: &str, objects: &[EditorGizmoObject]) -> EditorGizmoPass {
    draw_editor_gizmos("Editor/gizmos.lua", source, objects, ROOM)
}

const ROOM: EditorGizmoRoom = EditorGizmoRoom {
    shapes: MAX_GIZMO_SHAPES,
    handles: MAX_GIZMO_HANDLES,
};

#[test]
fn a_file_with_gizmos_and_no_run_is_accepted_and_one_with_neither_is_refused() {
    let only_gizmos = r#"return { name = "Door Reach", gizmos = { script = "door.lua",
        selected_only = true, draw = function(draw, object) end } }"#;
    let declaration = inspect_editor_script("Editor/g.lua", only_gizmos).unwrap();
    assert!(!declaration.runs);
    assert!(
        !declaration.in_tools(),
        "a gizmo-only file is not a command"
    );
    assert_eq!(
        declaration.gizmos,
        Some(EditorScriptGizmos {
            script: "door.lua".into(),
            selected_only: true,
            on_handle: false,
        })
    );
    let neither =
        inspect_editor_script("Editor/n.lua", r#"return { name = "Nothing" }"#).unwrap_err();
    assert!(neither.contains("needs run"), "{neither}");
    // Commands next to gizmos still need run.
    for extra in [
        r#"inspector = { script = "door.lua", buttons = { "Open" } }"#,
        r#"panel = { buttons = { "Refresh" } }"#,
        r#"shortcut = "Ctrl+Alt+G""#,
    ] {
        let source = format!(
            r#"return {{ name = "G", {extra}, gizmos = {{ script = "door.lua", draw = function() end }} }}"#
        );
        let error = inspect_editor_script("Editor/x.lua", &source).unwrap_err();
        assert!(error.contains("needs run"), "{extra}: {error}");
    }
    // A bad gizmos table names its field.
    let error = inspect_editor_script(
        "Editor/b.lua",
        r#"return { name = "B", gizmos = { script = "door.lua" } }"#,
    )
    .unwrap_err();
    assert!(error.contains("gizmos.draw"), "{error}");
    // Both together: a command that also draws.
    let both = inspect_editor_script(
        "Editor/c.lua",
        r#"return { name = "C", run = function() end,
            gizmos = { script = "door.lua", draw = function() end } }"#,
    )
    .unwrap();
    assert!(both.runs && both.in_tools() && both.gizmos.is_some());
    // run from a gizmo-only file is refused, not called.
    let mut host = NoHost;
    let error = crate::run_editor_script(
        "Editor/g.lua",
        only_gizmos,
        &[],
        &Default::default(),
        &mut host,
    )
    .unwrap_err();
    assert!(error.contains("no run function"), "{error}");
}

struct NoHost;
impl crate::EditorScriptHost for NoHost {
    fn selection(&mut self) -> Result<Vec<String>, String> {
        unreachable!()
    }
    fn select(&mut self, _: Vec<String>) -> Result<(), String> {
        unreachable!()
    }
    fn call(&mut self, _: &str, _: serde_json::Value) -> Result<serde_json::Value, String> {
        unreachable!()
    }
    fn print(&mut self, _: String) {}
    fn report(&mut self, _: crate::EditorScriptReportLine) {}
    fn write_asset(&mut self, _: &str, _: &[u8], _: bool) -> Result<(), String> {
        unreachable!()
    }
    fn read_asset(&mut self, _: &str) -> Result<String, String> {
        unreachable!()
    }
}

#[test]
fn a_pass_draws_each_object_by_host_debug_rules() {
    let result = pass(
        r#"return { name = "Reach", gizmos = { script = "door.lua", draw = function(draw, object)
            local p = object.position
            draw.line(p, { p[1] + object.properties.reach, p[2], p[3] }, { color = { 1, 0, 0 } })
            draw.ray(p, object.properties.target)
            draw.box(p, { 1, 1, 1 })
            draw.sphere(p, object.scale[3])
            draw.text(p, object.name .. (object.selected and " *" or ""))
            assert(math.abs(object.rotation[2] - 0.5) < 1e-9)
            -- Bad values skip the shape with one warning in all.
            draw.box(p, { -1, 1, 1 })
            draw.line(p, "nowhere")
            print("drew", object.id)
        end } }"#,
        &[object("a", true), object("b", false)],
    );
    assert_eq!(result.error, None);
    assert_eq!(result.shapes.len(), 10);
    assert_eq!(
        result.shapes[0].kind,
        DebugShapeKind::Line {
            from: [1.0, 2.0, 3.0],
            to: [5.0, 2.0, 3.0]
        }
    );
    assert_eq!(result.shapes[0].color, [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(
        result.shapes[3].kind,
        DebugShapeKind::Sphere {
            center: [1.0, 2.0, 3.0],
            radius: 2.0
        }
    );
    let labels: Vec<_> = result
        .shapes
        .iter()
        .filter_map(|shape| match &shape.kind {
            DebugShapeKind::Text { text, .. } => Some(text.to_string()),
            _ => None,
        })
        .collect();
    assert_eq!(labels, ["Object a *", "Object b"]);
    assert_eq!(result.printed, ["drew\ta", "drew\tb"]);
    assert_eq!(result.warnings.len(), 1, "{:?}", result.warnings);
    assert_eq!(result.warnings[0].0, EditorGizmoLimit::BadShape);
    assert!(
        result.warnings[0].1.contains("draw.box"),
        "{:?}",
        result.warnings
    );
}

#[test]
fn a_pass_stops_at_its_caps_with_one_warning_each() {
    // Shapes: the room left in the pass, then one warning.
    let source = r#"return { name = "Many", gizmos = { script = "door.lua", draw = function(draw, object)
        for n = 1, 600 do draw.line({ 0, 0, 0 }, { n, 0, 0 }) end
        for n = 1, 20 do print(n) end
    end } }"#;
    let room = EditorGizmoRoom {
        shapes: 100,
        handles: MAX_GIZMO_HANDLES,
    };
    let result = draw_editor_gizmos("Editor/m.lua", source, &[object("a", false)], room);
    assert_eq!(result.shapes.len(), 100);
    assert_eq!(result.printed.len(), 16);
    let kinds: Vec<_> = result.warnings.iter().map(|(kind, _)| *kind).collect();
    assert_eq!(kinds, [EditorGizmoLimit::Shapes, EditorGizmoLimit::Printed]);
    // Two objects of 600 lines stop at 1,024 in all.
    let result = pass(source, &[object("a", false), object("b", false)]);
    assert_eq!(result.shapes.len(), MAX_GIZMO_SHAPES);
    // Objects past 256 are not drawn for.
    let many: Vec<_> = (0..300).map(|n| object(&n.to_string(), false)).collect();
    let result = pass(
        r#"return { name = "Count", gizmos = { script = "door.lua", draw = function(draw, object)
            draw.text({ 0, 0, 0 }, object.id)
        end } }"#,
        &many,
    );
    assert_eq!(result.shapes.len(), MAX_GIZMO_OBJECTS);
    assert_eq!(result.warnings[0].0, EditorGizmoLimit::Objects);
}

#[test]
fn the_draw_function_has_no_editor_table_and_ends_at_its_instruction_budget() {
    let result = pass(
        r#"return { name = "Probe", gizmos = { script = "door.lua", draw = function(draw, object)
            assert(editor == nil and host == nil and io == nil and os == nil and require == nil)
            draw.text({ 0, 0, 0 }, "sandboxed")
        end } }"#,
        &[object("a", false)],
    );
    assert_eq!(result.error, None);
    assert_eq!(result.shapes.len(), 1);

    let started = std::time::Instant::now();
    let result = pass(
        r#"return { name = "Loop", gizmos = { script = "door.lua", draw = function(draw, object)
            draw.text({ 0, 0, 0 }, "before")
            while true do end
        end } }"#,
        &[object("a", false)],
    );
    assert_eq!(result.error, None, "a limit is a warning, not an error");
    assert_eq!(result.warnings[0].0, EditorGizmoLimit::Instructions);
    assert_eq!(result.shapes.len(), 1, "shapes before the stop are kept");
    assert!(started.elapsed() < std::time::Duration::from_secs(5));

    let result = pass(
        r#"return { name = "Big", gizmos = { script = "door.lua", draw = function(draw, object)
            local t = {}
            for n = 1, 64 do t[n] = ("x"):rep(1048576 + n) end
        end } }"#,
        &[object("a", false)],
    );
    assert_eq!(result.warnings[0].0, EditorGizmoLimit::Memory, "{result:?}");

    let result = pass(
        r#"return { name = "Bad", gizmos = { script = "door.lua", draw = function(draw, object)
            draw.text({ 0, 0, 0 }, "lost")
            error("broken on purpose")
        end } }"#,
        &[object("a", false)],
    );
    assert!(
        result
            .error
            .as_deref()
            .unwrap()
            .contains("broken on purpose"),
        "{result:?}"
    );
    assert!(result.shapes.is_empty());
}

const HANDLES: &str = r#"return { name = "Handles", gizmos = { script = "door.lua",
    draw = function(draw, object)
        draw.handle_position("spot", { 1, 2, 3 })
        draw.handle_slider("reach", object.position, { 0, 0, 2 }, object.properties.reach)
        draw.handle_radius("size", object.position, 1.5)
    end,
    on_handle = function(editor, object, id, value) end,
} }"#;

#[test]
fn handles_are_recorded_per_object_with_a_unit_axis() {
    let result = pass(HANDLES, &[object("a", false), object("b", true)]);
    assert!(result.warnings.is_empty(), "{:?}", result.warnings);
    assert_eq!(result.handles.len(), 6);
    assert_eq!(
        result.handles[1],
        EditorGizmoHandle {
            object: "a".into(),
            id: "reach".into(),
            kind: EditorHandleKind::Slider {
                origin: [1.0, 2.0, 3.0],
                axis: [0.0, 0.0, 1.0],
                value: 4.0,
            },
        }
    );
    assert_eq!(result.handles[3].object, "b");
    assert_eq!(
        result.handles[5].kind,
        EditorHandleKind::Radius {
            center: [1.0, 2.0, 3.0],
            radius: 1.5,
        }
    );
    let declaration = inspect_editor_script("Editor/h.lua", HANDLES).unwrap();
    assert!(declaration.gizmos.unwrap().on_handle);
}

#[test]
fn handles_need_on_handle_valid_values_and_stop_at_their_cap() {
    // Without on_handle: nothing, one warning.
    let source = HANDLES.replace("on_handle = function(editor, object, id, value) end,", "");
    let result = pass(&source, &[object("a", false)]);
    assert!(result.handles.is_empty());
    let kinds: Vec<_> = result.warnings.iter().map(|(kind, _)| *kind).collect();
    assert_eq!(kinds, [EditorGizmoLimit::NoHandleFunction]);

    // A bad value or a repeated id skips that handle with one warning.
    let result = pass(
        r#"return { name = "Bad", gizmos = { script = "door.lua",
            draw = function(draw, object)
                draw.handle_slider("a", { 0, 0, 0 }, { 0, 0, 0 }, 1)
                draw.handle_radius("b", { 0, 0, 0 }, -1)
                draw.handle_position("", { 0, 0, 0 })
                draw.handle_position("c", { 0, 0, 0 })
                draw.handle_position("c", { 1, 0, 0 })
            end,
            on_handle = function() end } }"#,
        &[object("a", false)],
    );
    assert_eq!(result.handles.len(), 1);
    let kinds: Vec<_> = result.warnings.iter().map(|(kind, _)| *kind).collect();
    assert_eq!(kinds, [EditorGizmoLimit::BadHandle]);
    assert!(
        result.warnings[0].1.contains("no length"),
        "{:?}",
        result.warnings
    );

    // 64 handles in a pass, then one warning.
    let result = pass(
        r#"return { name = "Many", gizmos = { script = "door.lua",
            draw = function(draw, object)
                for n = 1, 100 do draw.handle_position("h" .. n, { n, 0, 0 }) end
            end,
            on_handle = function() end } }"#,
        &[object("a", false)],
    );
    assert_eq!(result.handles.len(), MAX_GIZMO_HANDLES);
    assert_eq!(result.warnings[0].0, EditorGizmoLimit::Handles);
    // An on_handle that is not a function is refused when the file loads.
    let error = inspect_editor_script(
        "Editor/h.lua",
        r#"return { name = "H", gizmos = { script = "door.lua",
            draw = function() end, on_handle = 3 } }"#,
    )
    .unwrap_err();
    assert!(
        error.contains("gizmos.on_handle needs a function"),
        "{error}"
    );
}
