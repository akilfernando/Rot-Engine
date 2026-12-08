use super::*;
use crate::{inspect_editor_script, EditorScriptGizmos};
use rot_scene::debug_draw::DebugShapeKind;

fn object(id: &str, selected: bool) -> EditorGizmoObject {
    EditorGizmoObject {
        id: id.into(),
        name: format!("Object {id}"),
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
    draw_editor_gizmos("Editor/gizmos.lua", source, objects, MAX_GIZMO_SHAPES)
}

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
    fn selection(&mut self) -> Vec<String> {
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
    let result = draw_editor_gizmos("Editor/m.lua", source, &[object("a", false)], 100);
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
