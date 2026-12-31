use super::*;
use serde_json::json;
use std::sync::atomic::Ordering;

const BRICK: ImportScriptAsset = ImportScriptAsset {
    path: "Assets/Textures/brick.wall.png",
    kind: "texture",
};

fn run(body: &str) -> (Result<Json, ImportScriptError>, Vec<String>) {
    let mut lines = Vec::new();
    let source = format!("return {{ name = \"Rules\", import = function(asset)\n{body}\nend }}");
    let result = run_import_script(
        "Editor/rules.lua",
        &source,
        &BRICK,
        Arc::default(),
        &mut |line| lines.push(line),
    );
    (result.map(Json::Object), lines)
}

#[test]
fn import_reads_the_file_and_returns_settings() {
    let (result, lines) = run(r#"
        print(asset.path, asset.folder, asset.name, asset.extension, asset.kind)
        return { texture_filter = "pixel", texture_max_size = 512, labels = { "wall" } }"#);
    assert_eq!(
        result.unwrap(),
        json!({"texture_filter": "pixel", "texture_max_size": 512, "labels": ["wall"]})
    );
    assert_eq!(
        lines,
        ["Assets/Textures/brick.wall.png\tAssets/Textures\tbrick.wall\tpng\ttexture"]
    );
    assert_eq!(run("").0.unwrap(), json!({}));
    assert_eq!(run("return {}").0.unwrap(), json!({}));
}

#[test]
fn a_refusal_stands_even_when_the_script_catches_it() {
    for body in [
        "asset.refuse('use a .jpg')",
        "pcall(asset.refuse, 'use a .jpg') return { texture_filter = 'pixel' }",
        "pcall(asset.refuse, 'use a .jpg') error('later')",
    ] {
        assert_eq!(
            run(body).0,
            Err(ImportScriptError::Refused(
                "Editor/rules.lua:2: use a .jpg".into()
            )),
            "{body}"
        );
    }
}

#[test]
fn a_failure_names_the_script_and_the_line() {
    for (body, expected) in [
        ("\nlocal x = nil + 1", "Editor/rules.lua:3: "),
        ("return 4", "import returns a table of settings"),
        ("return { 'pixel' }", "import returns a table of settings"),
        ("return { lods = print }", "import settings support"),
        ("asset.refuse()", "asset.refuse needs a message"),
        ("return { scale = 0/0 }", "must be finite"),
        // Nothing but the file and the settings is in reach.
        ("editor.call('scene_inspect')", "Editor/rules.lua:2: "),
        ("io.open('x')", "Editor/rules.lua:2: "),
        ("os.time()", "Editor/rules.lua:2: "),
    ] {
        let Err(ImportScriptError::Failed(message)) = run(body).0 else {
            panic!("{body}");
        };
        assert!(message.contains(expected), "{body}: {message}");
        assert!(!message.contains("rot/"), "{message}");
    }
}

#[test]
fn an_endless_import_ends_at_its_limit_and_when_it_is_stopped() {
    assert!(matches!(
        run("while true do end").0,
        Err(ImportScriptError::Limit(_))
    ));
    // Stopped from inside the loop, as another thread would.
    let cancel = Arc::new(AtomicBool::new(false));
    let source = "return { name = 'Loop', import = function() while true do print('x') end end }";
    let stop = cancel.clone();
    let result = run_import_script("Editor/loop.lua", source, &BRICK, cancel, &mut |_| {
        stop.store(true, Ordering::SeqCst)
    });
    assert_eq!(result, Err(ImportScriptError::Cancelled));
}

#[test]
fn one_call_leaves_nothing_for_the_next() {
    let body = "string.seen = (string.seen or 0) + 1 return { labels = { tostring(string.seen) } }";
    let first = run(body).0;
    assert_eq!(run(body).0, first);
}
