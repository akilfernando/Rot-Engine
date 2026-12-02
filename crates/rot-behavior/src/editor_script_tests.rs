use super::*;
use serde_json::json;

#[derive(Default)]
struct Recorder {
    selection: Vec<String>,
    calls: Vec<(String, Json)>,
    printed: Vec<String>,
}

impl EditorScriptHost for Recorder {
    fn selection(&mut self) -> Vec<String> {
        self.selection.clone()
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
}

fn run(source: &str) -> (Result<(), String>, Recorder) {
    let mut host = Recorder {
        selection: vec!["cube".into(), "lamp".into()],
        ..Default::default()
    };
    let result = run_editor_script("Editor/test.lua", source, &mut host);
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
    let error = editor_script_name("Editor/spin.lua", "while true do end").unwrap_err();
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
            "getmetatable", "_G", "pcall", "xpcall" }) do
            if _ENV[name] ~= nil then error("exposed " .. name) end
        end
        if string.dump ~= nil then error("exposed string.dump") end
    end }"#);
    assert_eq!(result, Ok(()));
}

#[test]
fn names_come_from_the_file_and_bad_files_explain_themselves() {
    assert_eq!(
        editor_script_name(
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
        let error = editor_script_name("Editor/a.lua", source).unwrap_err();
        assert!(error.contains(expected), "{source}: {error}");
    }
}
