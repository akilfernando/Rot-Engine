use super::*;

/// A row that names part of the API: a host path, a library, a callback,
/// an editor-script function or a handle method or field.
fn names_api(signature: &str) -> bool {
    let head = signature.split(['(', ' ']).next().unwrap_or_default();
    ["host.", "vec3.", "euler.", "editor.", "canvas.", "on_"]
        .iter()
        .any(|prefix| head.starts_with(prefix))
        || head.split_once([':', '.']).is_some_and(|(class, member)| {
            class.chars().next().is_some_and(|c| c.is_ascii_uppercase())
                && identifier(class)
                && identifier(member)
        })
}

#[test]
fn every_api_row_of_the_lua_reference_is_annotated() {
    let annotations = annotations();
    let mut missing = Vec::new();
    let mut rows_checked = 0;
    for (signature, description) in rows(REFERENCE) {
        if !names_api(signature) {
            continue;
        }
        rows_checked += 1;
        let Some(entry) = entry(signature, description) else {
            missing.push(format!("{signature}: not read"));
            continue;
        };
        let found = match &entry.kind {
            Kind::Field => annotations.contains(&format!("---@field {} ", entry.name)),
            Kind::Callback(_) => annotations.contains(&format!("---@field {}? fun(", entry.name)),
            Kind::Function(_) | Kind::Method(_) => {
                let class = &entry.class;
                let separator = if matches!(entry.kind, Kind::Method(_)) {
                    ':'
                } else {
                    '.'
                };
                annotations.contains(&format!("function {class}{separator}{}(", entry.name))
            }
        };
        if !found {
            missing.push(format!("{signature}: not in the annotations"));
        }
    }
    assert!(missing.is_empty(), "{missing:#?}");
    assert!(rows_checked > 200, "only {rows_checked} rows were read");
    for expected in [
        "function RotHost.log(",
        "function RotHostUi.focus(",
        "function Object:has_tag(",
        "function vec3.add(a, b) end",
        "function euler.look(direction, up) end",
        "---@field on_update? fun(transform: RotTransform, properties: table, dt: number, host: RotHost)",
        "---@field on_late_update? fun(transform: RotTransform, properties: table, dt: number, host: RotHost)",
        "---@field on_predict? fun(state: any, input: any, dt: number, host: RotPredictHost)",
        "function Object:script(",
        "---@class Script\n---@field properties any ",
        "function Script:call(",
        "---@field ui RotHostUi",
        "---@field self Object",
        "---@type RotEditor\neditor = nil",
    ] {
        assert!(annotations.contains(expected), "{expected} missing");
    }
}

/// Every global a Script sees is either standard Lua, which a language
/// server knows, or annotated here; every member of the engine's libraries
/// is annotated; and what the sandbox leaves out is disabled.
#[test]
fn every_sandbox_global_is_known_to_the_language_server() {
    const STANDARD: &[&str] = &[
        "_G",
        "_VERSION",
        "assert",
        "error",
        "getmetatable",
        "ipairs",
        "math",
        "next",
        "pairs",
        "pcall",
        "print",
        "rawequal",
        "rawget",
        "rawlen",
        "rawset",
        "select",
        "setmetatable",
        "string",
        "table",
        "tonumber",
        "tostring",
        "type",
        "xpcall",
        "coroutine",
        "utf8",
        "require",
    ];
    let annotations = annotations();
    let luarc: serde_json::Value = serde_json::from_str(&luarc()).unwrap();
    let disabled = luarc["runtime.builtin"].as_object().unwrap();
    for (global, members) in rot_behavior::sandbox_globals().unwrap() {
        if STANDARD.contains(&global.as_str()) {
            assert!(
                !disabled.contains_key(&global),
                "{global} is in the sandbox but disabled"
            );
            continue;
        }
        assert!(
            annotations.contains(&format!("\n{global} = {{}}\n")),
            "{global} is not annotated"
        );
        for member in members {
            assert!(
                annotations.contains(&format!("function {global}.{member}(")),
                "{global}.{member} is not annotated"
            );
        }
    }
    let globals: Vec<_> = rot_behavior::sandbox_globals()
        .unwrap()
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    for library in disabled.keys().filter(|name| !name.contains('.')) {
        assert!(
            !globals.contains(library),
            "{library} is disabled but present"
        );
    }
}

#[test]
fn signatures_are_read_with_optional_arguments() {
    assert_eq!(
        entry("host.raycast(origin, direction [, options])", "Cast."),
        Some(Entry {
            class: "RotHost".into(),
            name: "raycast".into(),
            kind: Kind::Function(vec![
                Param {
                    name: "origin".into(),
                    optional: false
                },
                Param {
                    name: "direction".into(),
                    optional: false
                },
                Param {
                    name: "options".into(),
                    optional: true
                },
            ]),
            description: "Cast.".into(),
        })
    );
    assert_eq!(host_class("host.audio_bus"), "RotHostAudioBus");
    assert_eq!(
        params("a [, b [, c]]")
            .iter()
            .map(|param| (param.name.as_str(), param.optional))
            .collect::<Vec<_>>(),
        [("a", false), ("b", true), ("c", true)]
    );
    assert_eq!(
        params("{ x = 1, y = 2 }, volume?")
            .iter()
            .map(|param| (param.name.as_str(), param.optional))
            .collect::<Vec<_>>(),
        [("arg1", false), ("volume", true)]
    );
    assert_eq!(entry("collision_enter", "An event name."), None);
}

fn temporary(name: &str) -> std::path::PathBuf {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/tmp/P5B-150")
        .join(name);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    root
}

#[test]
fn the_editor_replaces_only_files_it_wrote_unless_told_to() {
    let root = temporary("completion_write");
    assert_eq!(write(&root, false).unwrap(), Outcome::Written);
    let luarc_text = std::fs::read_to_string(root.join(LUARC_FILE)).unwrap();
    assert!(luarc_text.contains(LUARC_MARK));
    assert!(std::fs::read_to_string(root.join(ANNOTATIONS_FILE))
        .unwrap()
        .starts_with(ANNOTATIONS_MARK));
    // Its own files are replaced without asking.
    assert_eq!(write(&root, false).unwrap(), Outcome::Written);

    // The creator's own .luarc.json is never replaced without asking.
    let own = "{ \"runtime.version\": \"Lua 5.1\" }\n";
    std::fs::write(root.join(LUARC_FILE), own).unwrap();
    std::fs::write(root.join(ANNOTATIONS_FILE), "-- mine\n").unwrap();
    assert_eq!(
        write(&root, false).unwrap(),
        Outcome::NotOurs(vec![LUARC_FILE, ANNOTATIONS_FILE])
    );
    assert_eq!(std::fs::read_to_string(root.join(LUARC_FILE)).unwrap(), own);
    // Unparseable JSON is not the editor's either.
    std::fs::write(root.join(LUARC_FILE), "{ // comment\n}").unwrap();
    assert_eq!(
        write(&root, false).unwrap(),
        Outcome::NotOurs(vec![LUARC_FILE, ANNOTATIONS_FILE])
    );
    // A folder in the way is never the editor's.
    std::fs::remove_file(root.join(ANNOTATIONS_FILE)).unwrap();
    std::fs::create_dir(root.join(ANNOTATIONS_FILE)).unwrap();
    assert_eq!(
        write(&root, false).unwrap(),
        Outcome::NotOurs(vec![LUARC_FILE, ANNOTATIONS_FILE])
    );
    std::fs::remove_dir(root.join(ANNOTATIONS_FILE)).unwrap();

    // Replace, once the creator says so.
    assert_eq!(write(&root, true).unwrap(), Outcome::Written);
    assert_eq!(
        std::fs::read_to_string(root.join(LUARC_FILE)).unwrap(),
        luarc()
    );
    let names: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(names.len(), 2, "no temporary file is left: {names:?}");
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn the_luarc_names_the_annotations_and_no_download() {
    let text = luarc();
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        value["workspace.library"],
        serde_json::json!([ANNOTATIONS_FILE])
    );
    assert_eq!(value["runtime.version"], "Lua 5.4");
    assert!(!text.contains("http"), "nothing is fetched: {text}");
    assert!(!annotations().contains("http://"));
}
