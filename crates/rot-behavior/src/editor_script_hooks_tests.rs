use super::EditorScriptHooks;
use crate::inspect_editor_script;

fn declared(body: &str) -> Result<crate::EditorScriptDeclaration, String> {
    inspect_editor_script(
        "Editor/rules.lua",
        &format!("return {{ name = \"Rules\", {body} }}"),
    )
}

#[test]
fn a_file_with_only_import_or_build_loads_and_is_not_a_command() {
    let none = EditorScriptHooks::default();
    for (body, hooks) in [
        (
            "import = function(asset) end",
            EditorScriptHooks {
                import: true,
                ..none
            },
        ),
        (
            "build = { before = function(build) end }",
            EditorScriptHooks {
                before_build: true,
                ..none
            },
        ),
        (
            "build = { after = function(build) end }",
            EditorScriptHooks {
                after_build: true,
                ..none
            },
        ),
        (
            "import = function() end, build = { before = function() end, after = function() end }",
            EditorScriptHooks {
                import: true,
                before_build: true,
                after_build: true,
            },
        ),
    ] {
        let declaration = declared(body).unwrap();
        assert_eq!(declaration.hooks, hooks, "{body}");
        assert!(hooks.any());
        assert!(!declaration.runs && !declaration.in_tools(), "{body}");
    }
}

#[test]
fn a_command_may_declare_them_too_and_most_declare_none() {
    let both = declared("run = function(editor) end, import = function(asset) end").unwrap();
    assert!(both.runs && both.in_tools() && both.hooks.import);
    let command = declared("run = function(editor) end").unwrap();
    assert!(!command.hooks.any());
}

#[test]
fn reading_a_file_calls_none_of_its_functions() {
    let declaration = declared(
        "import = function() error('import ran') end,
         build = { before = function() error('before ran') end, after = function() error('after ran') end }",
    )
    .unwrap();
    assert!(declaration.hooks.import && declaration.hooks.after_build);
}

#[test]
fn a_wrong_shape_or_a_misspelled_name_is_refused_with_the_right_one() {
    for (body, expected) in [
        ("import = true", "import needs a function"),
        ("import = { function() end }", "import needs a function"),
        ("build = function(build) end", "build needs a table"),
        ("build = {}", "build needs a table"),
        ("build = { function() end }", "build needs a table"),
        ("build = { before = 1 }", "build needs a table"),
        // A command with a misspelled check says so instead of never checking.
        (
            "run = function() end, build = { before = function() end, afer = function() end }",
            "build needs a table",
        ),
    ] {
        let error = declared(body).unwrap_err();
        assert!(error.contains(expected), "{body}: {error}");
    }
    let error = declared("").unwrap_err();
    assert!(error.contains("import or build"), "{error}");
    // Without a command there is nothing for keys or buttons to run.
    let error = declared("import = function() end, shortcut = \"Ctrl+Alt+R\"").unwrap_err();
    assert!(error.contains("shortcut needs run"), "{error}");
}
