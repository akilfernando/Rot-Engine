use super::*;
use serde_json::json;

#[derive(Default)]
struct Recorder {
    selection: Vec<String>,
    calls: Vec<(String, Json)>,
    printed: Vec<String>,
    reported: Vec<EditorScriptReportLine>,
    written: Vec<(String, Vec<u8>, bool)>,
}

impl EditorScriptHost for Recorder {
    fn selection(&mut self) -> Result<Vec<String>, String> {
        Ok(self.selection.clone())
    }
    fn select(&mut self, ids: Vec<String>) -> Result<(), String> {
        if ids.iter().any(|id| id == "missing") {
            return Err("no object has id missing".into());
        }
        self.selection = ids;
        Ok(())
    }
    fn call(&mut self, operation: &str, args: Json) -> Result<Json, String> {
        self.calls.push((operation.to_owned(), args.clone()));
        if operation == "scene_delete" {
            return Err("Object not found. (object_not_found)".into());
        }
        Ok(json!({"root_ids":["copy-1"], "changed":true, "parent_id":null}))
    }
    fn print(&mut self, line: String) {
        self.printed.push(line);
    }
    fn report(&mut self, line: EditorScriptReportLine) {
        self.reported.push(line);
    }
    fn write_asset(&mut self, path: &str, text: &[u8], overwrite: bool) -> Result<(), String> {
        if path == "refused.txt" {
            return Err("refused.txt is refused".into());
        }
        self.written
            .push((path.to_owned(), text.to_vec(), overwrite));
        Ok(())
    }
    fn read_asset(&mut self, path: &str) -> Result<String, String> {
        match self
            .written
            .iter()
            .rev()
            .find(|(written, ..)| written == path)
        {
            Some((_, text, _)) => Ok(String::from_utf8_lossy(text).into_owned()),
            None => Err(format!("{path} does not exist")),
        }
    }
}

fn run(source: &str) -> (Result<(), String>, Recorder) {
    let mut host = Recorder {
        selection: vec!["cube".into(), "lamp".into()],
        ..Default::default()
    };
    let result = run_editor_script(
        "Editor/test.lua",
        source,
        &[],
        &EditorScriptContext::default(),
        &mut host,
    );
    (result, host)
}

#[test]
fn script_reads_selection_calls_operations_prints_and_selects() {
    let (result, host) = run(r#"
        return { name = "Copy", run = function(editor)
            local selected = editor.selection()
            print("first", selected[1], #selected, 2.5, nil, true)
            local copy = editor.call("scene_duplicate", { object_ids = { selected[1] } })
            assert(copy.parent_id == nil)
            editor.call("scene_transform", {
                object_id = copy.root_ids[1],
                transform = { translation = { 1, 0, 0 }, rotation = { 0, 0, 0 }, scale = { 1, 1, 1 } },
            })
            editor.call("scene_inspect")
            editor.select({ copy.root_ids[1], "cube" })
        end }
    "#);
    assert_eq!(result, Ok(()));
    assert_eq!(host.printed, ["first\tcube\t2\t2.5\tnil\ttrue"]);
    assert_eq!(host.selection, ["copy-1", "cube"]);
    let operations: Vec<_> = host.calls.iter().map(|(op, _)| op.as_str()).collect();
    assert_eq!(
        operations,
        ["scene_duplicate", "scene_transform", "scene_inspect"]
    );
    assert_eq!(host.calls[0].1, json!({"object_ids":["cube"]}));
    assert_eq!(
        host.calls[1].1["transform"]["translation"],
        json!([1, 0, 0])
    );
    assert_eq!(host.calls[2].1, json!({}));
}

#[test]
fn operations_off_the_allowlist_are_refused_by_name_before_dispatch() {
    for operation in [
        "scene_save",
        "asset_import",
        "scene_undo",
        "behavior_runtime_play",
        "no_such_operation",
    ] {
        let (result, host) = run(&format!(
            r#"return {{ name = "Bad", run = function(editor)
                editor.call("{operation}", {{}})
            end }}"#
        ));
        let error = result.unwrap_err();
        assert!(
            error.contains(&format!(
                "editor.call: {operation} is not available to editor scripts"
            )),
            "{error}"
        );
        assert!(host.calls.is_empty(), "{operation} reached the editor");
    }
    for allowed in EDITOR_SCRIPT_OPERATIONS {
        assert!(
            !allowed.contains("save")
                && !allowed.contains("undo")
                && !allowed.contains("redo")
                && !allowed.contains("import")
                && !allowed.contains("runtime")
                && !allowed.contains("build")
                && !allowed.contains("export"),
            "{allowed}"
        );
    }
}

#[test]
fn an_operation_error_ends_the_run_with_its_message() {
    let (result, host) = run(r#"
        return { name = "Two then fail", run = function(editor)
            editor.call("scene_rename", { object_id = "cube", name = "A" })
            editor.call("scene_rename", { object_id = "cube", name = "B" })
            editor.call("scene_delete", { object_id = "gone" })
            editor.call("scene_rename", { object_id = "cube", name = "C" })
        end }
    "#);
    let error = result.unwrap_err();
    assert!(
        error.contains("scene_delete: Object not found. (object_not_found)"),
        "{error}"
    );
    assert!(!error.contains("stack traceback"), "{error}");
    assert_eq!(host.calls.len(), 3);
    let (result, _) =
        run(r#"return { name = "Raise", run = function() error("custom stop") end }"#);
    assert!(result.unwrap_err().contains("custom stop"));
    let (result, _) = run(r#"return { name = "Bad select", run = function(editor)
        editor.select({ "missing" }) end }"#);
    assert!(result
        .unwrap_err()
        .contains("editor.select: no object has id missing"));
}

#[test]
fn the_instruction_budget_stops_an_endless_loop() {
    let started = std::time::Instant::now();
    let (result, host) = run(r#"return { name = "Spin", run = function(editor)
        editor.call("scene_inspect")
        while true do end
    end }"#);
    let error = result.unwrap_err();
    assert!(error.contains("instruction budget exhausted"), "{error}");
    assert_eq!(host.calls.len(), 1);
    assert!(started.elapsed() < std::time::Duration::from_secs(20));
    // A loop at load time is stopped too.
    let error = name_of("Editor/spin.lua", "while true do end").unwrap_err();
    assert!(error.contains("instruction budget exhausted"), "{error}");
}

#[test]
fn memory_and_call_limits_hold() {
    let (result, _) = run(r#"return { name = "Grow", run = function()
        local parts = {}
        for i = 1, 100000000 do parts[i] = string.rep("x", 1024) .. i end
    end }"#);
    let error = result.unwrap_err();
    assert!(
        error.contains("memory") || error.contains("not enough"),
        "{error}"
    );
    let (result, host) = run(r#"return { name = "Many", run = function(editor)
        for i = 1, 2000 do editor.call("scene_inspect") end
    end }"#);
    assert!(result
        .unwrap_err()
        .contains("at most 1024 editor.call calls"));
    assert_eq!(host.calls.len(), 1024);
}

#[test]
fn the_sandbox_has_no_file_process_or_loader_access() {
    let (result, _) = run(r#"return { name = "Probe", run = function()
        for _, name in ipairs({ "io", "os", "package", "require", "load", "loadstring",
            "dofile", "loadfile", "debug", "collectgarbage", "rawset", "setmetatable",
            "getmetatable", "_G", "xpcall" }) do
            if _ENV[name] ~= nil then error("exposed " .. name) end
        end
        -- The Script pcall, which never catches a limit.
        if type(pcall) ~= "function" then error("no pcall") end
        if string.dump ~= nil then error("exposed string.dump") end
    end }"#);
    assert_eq!(result, Ok(()));
}

#[test]
fn names_come_from_the_file_and_bad_files_explain_themselves() {
    assert_eq!(
        name_of(
            "Editor/a.lua",
            r#"print("loading") return { name = "  Scatter Copies ", run = function() end }"#
        ),
        Ok("Scatter Copies".into())
    );
    for (source, expected) in [
        ("return 5", "returns { name"),
        ("return { run = function() end }", "needs a name"),
        (r#"return { name = "X" }"#, "needs run = function"),
        ("return {", "Editor/a.lua"),
    ] {
        let error = name_of("Editor/a.lua", source).unwrap_err();
        assert!(error.contains(expected), "{source}: {error}");
    }
}

fn name_of(chunk: &str, source: &str) -> Result<String, String> {
    inspect_editor_script(chunk, source).map(|declaration| declaration.name)
}

#[test]
fn arguments_take_property_types_in_source_order() {
    let declaration = inspect_editor_script(
        "Editor/scatter.lua",
        r#"return {
            name = "Scatter Copies",
            arguments = {
                count = 20, radius = 4.5, around = "object", label = "Copy",
                offset = { 0, 1, 0 }, lines = { "a", "b" }, snap = true,
                mesh = "asset", template = "prefab", cue = "sound",
            },
            run = function(editor, args, context) end,
        }"#,
    )
    .unwrap();
    assert_eq!(declaration.name, "Scatter Copies");
    assert_eq!(declaration.inspector, None);
    let names: Vec<_> = declaration
        .arguments
        .iter()
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "count", "radius", "around", "label", "offset", "lines", "snap", "mesh", "template",
            "cue"
        ]
    );
    let value = |name: &str| {
        declaration
            .arguments
            .iter()
            .find(|(field, _)| field == name)
            .map(|(_, value)| value.clone())
            .unwrap()
    };
    assert_eq!(value("count"), PropertyValue::Number(20.0));
    assert_eq!(value("radius"), PropertyValue::Number(4.5));
    assert_eq!(value("around"), PropertyValue::ObjectRef(None));
    assert_eq!(value("label"), PropertyValue::Text("Copy".into()));
    assert_eq!(value("offset"), PropertyValue::Vec3([0.0, 1.0, 0.0]));
    assert_eq!(
        value("lines"),
        PropertyValue::TextList(vec!["a".into(), "b".into()])
    );
    assert_eq!(value("snap"), PropertyValue::Bool(true));
    assert_eq!(value("mesh"), PropertyValue::AssetRef(None));
    assert_eq!(value("template"), PropertyValue::PrefabRef(None));
    assert!(matches!(value("cue"), PropertyValue::SoundRef(_)));

    // A file without the new tables declares neither.
    let plain = inspect_editor_script(
        "Editor/plain.lua",
        r#"return { name = "Plain", run = function(editor) end }"#,
    )
    .unwrap();
    assert!(plain.arguments.is_empty());
    assert_eq!(plain.inspector, None);
}

#[test]
fn the_inspector_table_names_a_script_and_its_buttons() {
    let declaration = inspect_editor_script(
        "Editor/door.lua",
        r#"return {
            name = "Door",
            inspector = { script = "door.lua", buttons = { "Open", " Close " } },
            run = function() end,
        }"#,
    )
    .unwrap();
    assert_eq!(
        declaration.inspector,
        Some(EditorScriptInspector {
            script: "door.lua".into(),
            buttons: vec!["Open".into(), "Close".into()],
        })
    );
}

#[test]
fn a_bad_table_names_its_field_and_limits_hold() {
    let many_arguments = (0..=MAX_EDITOR_SCRIPT_ARGUMENTS)
        .map(|index| format!("a{index} = {index}"))
        .collect::<Vec<_>>()
        .join(", ");
    let many_buttons = (0..=MAX_EDITOR_SCRIPT_BUTTONS)
        .map(|index| format!("\"B{index}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let too_many_arguments = format!("arguments = {{ {many_arguments} }}");
    let too_many_buttons =
        format!("inspector = {{ script = \"door.lua\", buttons = {{ {many_buttons} }} }}");
    for (tables, expected) in [
        ("arguments = 5", "arguments needs a table"),
        (
            "arguments = { count = function() end }",
            "argument \"count\" needs a number",
        ),
        (
            "arguments = { [\"bad name\"] = 1 }",
            "argument \"bad name\"",
        ),
        (
            "arguments = { offset = { 1, 2 } }",
            "argument \"offset\" needs",
        ),
        ("arguments = { big = 1/0 }", "argument \"big\""),
        (
            "arguments = { jump = { curve = \"linear\" } }",
            "argument \"jump\" is a curve; editor script arguments cannot be curves",
        ),
        (too_many_arguments.as_str(), "argument limit exceeded"),
        ("inspector = true", "inspector needs a table"),
        ("inspector = { buttons = { \"Open\" } }", "inspector.script"),
        ("inspector = { script = \"door.lua\" }", "inspector.buttons"),
        (
            "inspector = { script = \"door.lua\", buttons = {} }",
            "inspector.buttons",
        ),
        (
            "inspector = { script = \"door.lua\", buttons = { \"A\", \"A\" } }",
            "inspector.buttons",
        ),
        (
            "inspector = { script = \"door.lua\", buttons = { \"A\", 2 } }",
            "inspector.buttons",
        ),
        (too_many_buttons.as_str(), "inspector.buttons"),
    ] {
        let source = format!("return {{ name = \"X\", {tables}, run = function() end }}");
        let error = inspect_editor_script("Editor/x.lua", &source).unwrap_err();
        assert!(error.contains(expected), "{tables}: {error}");
    }
}

#[test]
fn run_receives_arguments_and_context_and_one_parameter_runs_still_work() {
    let source = r#"return {
        name = "Report",
        arguments = { count = 1, around = "object" },
        run = function(editor, args, context)
            print(args.count, args.around, args.offset[2], args.snap, #args.lines,
                context.object, context.button)
        end,
    }"#;
    let mut host = Recorder::default();
    let arguments = [
        ("count".to_owned(), PropertyValue::Number(7.0)),
        ("around".to_owned(), PropertyValue::ObjectRef(None)),
        ("offset".to_owned(), PropertyValue::Vec3([0.0, 2.5, 0.0])),
        ("snap".to_owned(), PropertyValue::Bool(true)),
        (
            "lines".to_owned(),
            PropertyValue::TextList(vec!["a".into(), "b".into()]),
        ),
    ];
    let context = EditorScriptContext {
        object: Some("door".into()),
        button: Some("Open".into()),
    };
    run_editor_script("Editor/report.lua", source, &arguments, &context, &mut host).unwrap();
    assert_eq!(host.printed, ["7\t\t2.5\ttrue\t2\tdoor\tOpen"]);

    // A Tools run has no object or button; a reference holds its id.
    let mut host = Recorder::default();
    let arguments = [(
        "around".to_owned(),
        PropertyValue::ObjectRef(Some("cube".into())),
    )];
    run_editor_script(
        "Editor/report.lua",
        r#"return { name = "R", run = function(editor, args, context)
            print(args.around, context.object, context.button)
        end }"#,
        &arguments,
        &EditorScriptContext::default(),
        &mut host,
    )
    .unwrap();
    assert_eq!(host.printed, ["cube\tnil\tnil"]);

    // Values over the Script property limits never reach Lua.
    let long = "x".repeat(rot_scene::MAX_PROPERTY_TEXT_BYTES + 1);
    for arguments in [
        vec![("text".to_owned(), PropertyValue::Text(long))],
        vec![("n".to_owned(), PropertyValue::Number(f64::NAN))],
        vec![("bad name".to_owned(), PropertyValue::Number(1.0))],
        vec![(
            "jump".to_owned(),
            PropertyValue::Curve(rot_scene::CurvePreset::Linear.curve()),
        )],
        (0..=MAX_EDITOR_SCRIPT_ARGUMENTS)
            .map(|index| (format!("a{index}"), PropertyValue::Number(1.0)))
            .collect(),
    ] {
        let mut host = Recorder::default();
        let error = run_editor_script(
            "Editor/report.lua",
            r#"return { name = "R", run = function() print("ran") end }"#,
            &arguments,
            &EditorScriptContext::default(),
            &mut host,
        )
        .unwrap_err();
        assert!(host.printed.is_empty(), "{error}");
    }
}

#[test]
fn the_panel_table_declares_buttons_and_hides_the_tools_entry_unless_menu_is_set() {
    let declare = |tables: &str| {
        inspect_editor_script(
            "Editor/report.lua",
            &format!("return {{ name = \"Report\", {tables} run = function() end }}"),
        )
    };
    let plain = declare("").unwrap();
    assert_eq!((plain.panel.clone(), plain.menu), (None, false));
    assert!(plain.in_tools());

    let panel = declare("panel = { buttons = { \"Refresh\", \" Select Them \" } },").unwrap();
    assert_eq!(
        panel.panel,
        Some(EditorScriptPanel {
            buttons: vec!["Refresh".into(), "Select Them".into()],
        })
    );
    assert!(!panel.in_tools());
    let both = declare("panel = { buttons = { \"Refresh\" } }, menu = true,").unwrap();
    assert!(both.panel.is_some() && both.in_tools());

    let many = (0..=MAX_EDITOR_SCRIPT_BUTTONS)
        .map(|index| format!("\"B{index}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let long = "x".repeat(41);
    for (tables, expected) in [
        ("panel = true,".to_owned(), "panel needs a table"),
        ("panel = {},".to_owned(), "panel.buttons"),
        ("panel = { buttons = {} },".to_owned(), "panel.buttons"),
        (
            "panel = { buttons = { \"A\", \"A\" } },".to_owned(),
            "panel.buttons",
        ),
        (
            format!("panel = {{ buttons = {{ \"{long}\" }} }},"),
            "panel.buttons",
        ),
        (
            format!("panel = {{ buttons = {{ {many} }} }},"),
            "panel.buttons",
        ),
        (
            "panel = { buttons = { \"A\" } }, menu = 1,".to_owned(),
            "menu needs true or false",
        ),
    ] {
        let error = declare(&tables).unwrap_err();
        assert!(error.contains(expected), "{tables}: {error}");
    }
}

const REPORTER: &str = r#"return {
    name = "Report",
    run = function(editor, args, context)
        editor.report("plain " .. tostring(context.panel) .. " " .. tostring(context.button))
        editor.report_object("cube", "line\nbreak")
        editor.report(42)
    end,
}"#;

#[test]
fn a_panel_run_reports_lines_and_objects_with_its_button() {
    let mut host = Recorder::default();
    run_editor_panel_script("Editor/report.lua", REPORTER, &[], "Refresh", &mut host).unwrap();
    assert!(host.printed.is_empty());
    assert_eq!(
        host.reported,
        [
            EditorScriptReportLine {
                text: "plain true Refresh".into(),
                ..Default::default()
            },
            EditorScriptReportLine {
                object: Some("cube".into()),
                text: "line break".into(),
                ..Default::default()
            },
            EditorScriptReportLine {
                text: "42".into(),
                ..Default::default()
            },
        ]
    );

    // A bad id ends the run with a message.
    let mut host = Recorder::default();
    let error = run_editor_panel_script(
        "Editor/report.lua",
        r#"return { name = "R", run = function(editor) editor.report_object("bad id!", "x") end }"#,
        &[],
        "Refresh",
        &mut host,
    )
    .unwrap_err();
    assert!(error.contains("editor.report_object needs"), "{error}");
}

#[test]
fn outside_a_panel_reports_print_to_the_console() {
    let mut host = Recorder::default();
    run_editor_script(
        "Editor/report.lua",
        REPORTER,
        &[],
        &EditorScriptContext::default(),
        &mut host,
    )
    .unwrap();
    assert!(host.reported.is_empty());
    assert_eq!(host.printed, ["plain false nil", "line\nbreak", "42"]);
}

#[test]
fn a_long_report_is_cut_to_its_limits_and_the_run_continues() {
    let mut host = Recorder::default();
    run_editor_panel_script(
        "Editor/report.lua",
        r#"return { name = "R", run = function(editor)
            editor.report(string.rep("é", 400))
            for n = 1, 600 do editor.report_object("cube", "row " .. n) end
            editor.call("scene_inspect")
        end }"#,
        &[],
        "Refresh",
        &mut host,
    )
    .unwrap();
    assert_eq!(host.reported.len(), MAX_EDITOR_SCRIPT_REPORT_LINES + 1);
    let first = &host.reported[0].text;
    assert!(
        first.len() <= 512 + '…'.len_utf8() && first.ends_with('…'),
        "{first}"
    );
    assert_eq!(
        host.reported[MAX_EDITOR_SCRIPT_REPORT_LINES - 1].text,
        format!("row {}", MAX_EDITOR_SCRIPT_REPORT_LINES - 1)
    );
    assert_eq!(
        host.reported.last().unwrap(),
        &EditorScriptReportLine {
            text: format!("Report truncated after {MAX_EDITOR_SCRIPT_REPORT_LINES} lines."),
            ..Default::default()
        }
    );
    // The run went on past the limit.
    assert_eq!(host.calls.len(), 1);
}

#[test]
fn a_shortcut_declaration_reads_back_its_canonical_text_and_a_bad_one_only_warns() {
    let declare = |shortcut: &str| {
        inspect_editor_script(
            "Editor/scatter.lua",
            &format!(
                r#"return {{ name = "Scatter", shortcut = {shortcut}, run = function() end }}"#
            ),
        )
        .unwrap()
    };
    let declaration = declare(r#""shift+ctrl+g""#);
    let shortcut = declaration.shortcut.unwrap();
    assert_eq!(shortcut.to_string(), "Ctrl+Shift+G");
    assert!(declaration.warnings.is_empty());
    // The canonical text declares the same keys.
    assert_eq!(declare(&format!("\"{shortcut}\"")).shortcut, Some(shortcut));
    // No shortcut is the default.
    let plain = inspect_editor_script(
        "Editor/plain.lua",
        r#"return { name = "Plain", run = function() end }"#,
    )
    .unwrap();
    assert_eq!((plain.shortcut, plain.warnings.len()), (None, 0));
    // A bare key, Shift alone or a non-text value is ignored with a warning;
    // the script still loads.
    for bad in [r#""G""#, r#""Shift+G""#, "5", "{}"] {
        let declaration = declare(bad);
        assert_eq!(declaration.name, "Scatter");
        assert_eq!(declaration.shortcut, None, "{bad}");
        assert_eq!(declaration.warnings.len(), 1, "{bad}");
        assert!(
            declaration.warnings[0].starts_with("shortcut needs"),
            "{bad}"
        );
    }
}

#[test]
fn write_and_read_asset_pass_the_path_text_and_overwrite_to_the_editor() {
    let (result, host) = run(r#"
        return { name = "Files", run = function(editor)
            editor.write_asset("Data/levels.lua", "return { 1, 2 }")
            editor.write_asset("Data/levels.lua", "return { 3 }", { overwrite = true })
            editor.write_asset("notes.txt", "a\0b", { overwrite = false })
            assert(editor.read_asset("Data/levels.lua") == "return { 3 }")
            print(editor.read_asset("notes.txt"):len())
        end }
    "#);
    assert_eq!(result, Ok(()));
    assert_eq!(
        host.written,
        [
            ("Data/levels.lua".into(), b"return { 1, 2 }".to_vec(), false),
            ("Data/levels.lua".into(), b"return { 3 }".to_vec(), true),
            ("notes.txt".into(), b"a\0b".to_vec(), false),
        ]
    );
    assert_eq!(host.printed, ["3"]);
}

#[test]
fn bad_file_arguments_and_editor_refusals_end_the_run_with_the_call_named() {
    for (call, expected) in [
        (
            "editor.write_asset(5, 'x')",
            "editor.write_asset needs a path and a text",
        ),
        (
            "editor.write_asset('a.txt')",
            "editor.write_asset needs a path and a text",
        ),
        (
            "editor.write_asset('a.txt', {})",
            "editor.write_asset needs a path and a text",
        ),
        (
            "editor.write_asset('a.txt', 'x', true)",
            "options are { overwrite = true } or nothing",
        ),
        (
            "editor.write_asset('a.txt', 'x', { overwrite = 'yes' })",
            "options are { overwrite = true } or nothing",
        ),
        (
            "editor.write_asset('a.txt', 'x', { replace = true })",
            "options are { overwrite = true } or nothing",
        ),
        (
            "editor.write_asset('a\\255.txt', 'x')",
            "editor.write_asset: the path is not UTF-8 text",
        ),
        (
            "editor.write_asset('refused.txt', 'x')",
            "editor.write_asset: refused.txt is refused",
        ),
        ("editor.read_asset(nil)", "editor.read_asset needs a path"),
        (
            "editor.read_asset('missing.txt')",
            "editor.read_asset: missing.txt does not exist",
        ),
    ] {
        let (result, host) = run(&format!(
            "return {{ name = \"Files\", run = function(editor) {call} end }}"
        ));
        let error = result.unwrap_err();
        assert!(error.contains(expected), "{call}: {error}");
        assert!(!error.contains("stack traceback"), "{error}");
        assert!(host.written.is_empty(), "{call}");
    }
}

/// The `editor` table holds exactly these calls: nothing that starts a
/// program, opens a socket or loads code, and the sandbox is unchanged.
#[test]
fn the_editor_table_holds_only_the_documented_calls() {
    let (result, host) = run(r#"
        return { name = "Keys", run = function(editor)
            local keys = {}
            for key in pairs(editor) do keys[#keys + 1] = key end
            table.sort(keys)
            print(table.concat(keys, " "))
            for _, name in ipairs({ "io", "os", "package", "require", "load", "dofile",
                "loadfile", "debug", "host" }) do
                if _ENV[name] ~= nil then error("exposed " .. name) end
            end
        end }
    "#);
    assert_eq!(result, Ok(()));
    assert_eq!(
        host.printed,
        [
            "call copy_asset create_material delete_asset move_asset read_asset report \
          report_heading report_object report_progress report_row report_separator select \
          selection write_asset"
        ]
    );
}

#[test]
fn report_rows_keep_their_layout_in_a_panel_and_print_as_text_outside() {
    let source = r#"return { name = "Rows", run = function(editor)
        editor.report_heading("Summary")
        editor.report_row("Objects", 12)
        editor.report_separator()
        editor.report_progress("Done", 1.5)
    end }"#;
    let mut host = Recorder::default();
    run_editor_panel_script("Editor/rows.lua", source, &[], "Refresh", &mut host).unwrap();
    let kinds: Vec<_> = host
        .reported
        .iter()
        .map(|line| (line.text.as_str(), line.kind.clone()))
        .collect();
    assert_eq!(
        kinds,
        [
            ("Summary", EditorScriptReportKind::Heading),
            (
                "Objects",
                EditorScriptReportKind::Row { value: "12".into() }
            ),
            ("", EditorScriptReportKind::Separator),
            ("Done", EditorScriptReportKind::Progress { fraction: 1.0 }),
        ]
    );
    let (result, host) = run(source);
    assert_eq!(result, Ok(()));
    assert_eq!(
        host.printed,
        ["Summary", "Objects: 12", "----", "Done: 100%"]
    );
    let (result, _) = run(r#"return { name = "R", run = function(editor)
        editor.report_progress("Done", "half") end }"#);
    assert!(result.unwrap_err().contains("report_progress needs"));
}

#[test]
fn file_calls_reach_the_host_and_refuse_values_that_are_not_paths() {
    // The default host refuses them; the editor implements them.
    let (result, _) = run(r#"return { name = "F", run = function(editor)
        editor.move_asset("a.png", "b.png") end }"#);
    assert!(
        result
            .unwrap_err()
            .contains("editor.move_asset: this call is not available"),
        "refused by the default host"
    );
    for (call, expected) in [
        (
            r#"editor.copy_asset("a.png")"#,
            "editor.copy_asset needs two paths",
        ),
        (
            r#"editor.delete_asset(3)"#,
            "editor.delete_asset needs a path",
        ),
        (
            r#"editor.create_material({})"#,
            "editor.create_material needs a path",
        ),
    ] {
        let source = format!(r#"return {{ name = "F", run = function(editor) {call} end }}"#);
        let (result, _) = run(&source);
        let error = result.unwrap_err();
        assert!(error.contains(expected), "{call}: {error}");
    }
}

#[test]
fn on_handle_runs_with_the_editor_the_object_the_id_and_the_value() {
    let source = r#"return { name = "Gate Handle", gizmos = { script = "gate.lua",
        draw = function(draw, object) end,
        on_handle = function(editor, object, id, value)
            print(object.id, object.properties.reach, id, type(value) == "table" and value[3] or value)
            editor.call("scene_rename", { object_id = object.id, name = "Moved" })
        end } }"#;
    let object = crate::EditorGizmoObject {
        id: "gate".into(),
        name: "Gate".into(),
        component: "gate-script".into(),
        selected: false,
        position: [0.0; 3],
        rotation: [0.0; 3],
        scale: [1.0; 3],
        properties: vec![("reach".into(), PropertyValue::Number(2.0))],
    };
    let mut host = Recorder::default();
    for value in [
        crate::EditorHandleValue::Number(3.5),
        crate::EditorHandleValue::Point([1.0, 2.0, 7.0]),
    ] {
        run_editor_handle("Editor/h.lua", source, &object, "open", &value, &mut host).unwrap();
    }
    assert_eq!(host.printed, ["gate\t2\topen\t3.5", "gate\t2\topen\t7"]);
    assert_eq!(host.calls.len(), 2);
    // A file without on_handle cannot run as a handle.
    let error = run_editor_handle(
        "Editor/h.lua",
        r#"return { name = "N", run = function() end }"#,
        &object,
        "open",
        &crate::EditorHandleValue::Number(1.0),
        &mut host,
    )
    .unwrap_err();
    assert!(
        error.contains("no longer declares gizmos.on_handle"),
        "{error}"
    );
}
