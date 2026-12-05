//! Lists of numbers and references through `scene_components_edit`, and
//! the completion files through `project_lua_completion_write`.
use super::*;
use crate::workspace::Action;
use rot_scene::{
    component_scene::{ComponentScene, ComponentSession},
    Scene, Session,
};

fn project(name: &str) -> std::path::PathBuf {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/tmp/P5B-150")
        .join(name);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    root
}

#[test]
fn number_and_object_lists_are_set_through_mcp_with_undo() {
    let root = project("mcp_lists");
    let path = root.join("scene.json");
    let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    let id = scene.objects[0].id.clone();
    let other = scene.objects[1].id.clone();
    scene.objects[0].components.push(
        serde_json::from_value(json!({
            "id":"patrol", "enabled":true, "type":"script", "source_kind":"asset",
            "binding":{"object_id":id, "enabled":true, "source_id":"patrol-lua",
                "properties":{
                    "waits":{"type":"number_list", "value":[1.0]},
                    "stops":{"type":"object_list", "value":[null]},
                    "speed":{"type":"number", "value":2.0}
                }}
        }))
        .unwrap(),
    );
    scene.save_new(&path).unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    let set = |editor: &mut ComponentWorkspace, edit: Value| {
        let mut edit = edit;
        edit["object_id"] = json!(id);
        edit["component_id"] = json!("patrol");
        editor.ai_command(
            "session",
            "scene_components_edit",
            &json!({
                "expected_session_token":"session",
                "expected_revision":editor.session.revision().to_string(),
                "edits":[edit]
            }),
        )
    };
    let property = |editor: &mut ComponentWorkspace, name: &str| {
        editor
            .inspect_components(&json!({"object_id":id, "component_id":"patrol"}))
            .unwrap()["component"]["binding"]["properties"][name]
            .clone()
    };
    let edited = set(
        &mut editor,
        json!({"operation":"set_script_number", "name":"waits", "value":[0.5, 2, 3]}),
    );
    assert_eq!(edited["ok"], true, "{edited}");
    assert_eq!(
        property(&mut editor, "waits"),
        json!({"type":"number_list", "value":[0.5, 2.0, 3.0]})
    );
    let edited = set(
        &mut editor,
        json!({"operation":"set_script_reference", "name":"stops", "reference_kind":"object",
            "value":[other, null, id]}),
    );
    assert_eq!(edited["ok"], true, "{edited}");
    assert_eq!(
        property(&mut editor, "stops"),
        json!({"type":"object_list", "value":[other, null, id]})
    );

    let revision = editor.session.revision();
    let too_many: Vec<f64> = (0..65).map(f64::from).collect();
    for edit in [
        // A list is not a number, and a number is not a list.
        json!({"operation":"set_script_number", "name":"speed", "value":[1]}),
        json!({"operation":"set_script_number", "name":"waits", "value":1}),
        json!({"operation":"set_script_number", "name":"waits", "value":too_many}),
        // A list of objects takes only objects that exist.
        json!({"operation":"set_script_reference", "name":"stops", "reference_kind":"object",
            "value":["missing"]}),
        json!({"operation":"set_script_reference", "name":"stops", "reference_kind":"object",
            "value":id}),
        json!({"operation":"set_script_reference", "name":"stops", "reference_kind":"scene",
            "value":[null]}),
        // There are no lists of sounds.
        json!({"operation":"set_script_reference", "name":"stops", "reference_kind":"sound",
            "value":[null]}),
    ] {
        let refused = set(&mut editor, edit.clone());
        assert_eq!(refused["ok"], false, "{edit}: {refused}");
    }
    assert_eq!(editor.session.revision(), revision);

    // null resets a list to its declaration.
    let reset = set(
        &mut editor,
        json!({"operation":"set_script_number", "name":"waits", "value":null}),
    );
    assert_eq!(reset["ok"], true, "{reset}");
    assert_eq!(property(&mut editor, "waits"), Value::Null);
    editor.command(Action::Undo);
    editor.command(Action::Undo);
    editor.command(Action::Undo);
    assert_eq!(editor.session.scene(), &scene, "one Undo step each");
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn completion_files_are_written_through_mcp_but_never_over_the_creators_own() {
    let root = project("mcp_completion");
    let path = root.join("scene.json");
    ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap())
        .unwrap()
        .save_new(&path)
        .unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    let call = |editor: &mut ComponentWorkspace, args: Value| {
        editor.ai_command("session", "project_lua_completion_write", &args)
    };
    let guards = |editor: &ComponentWorkspace| {
        json!({"expected_session_token":"session",
            "expected_revision":editor.session.revision().to_string()})
    };
    let revision = editor.session.revision();
    let args = guards(&editor);
    let written = call(&mut editor, args);
    assert_eq!(written["ok"], true, "{written}");
    assert_eq!(
        written["result"]["written"],
        json!([".luarc.json", "rot-lua-api.lua"])
    );
    assert!(root.join(".luarc.json").is_file());
    assert!(root.join("rot-lua-api.lua").is_file());
    assert_eq!(
        editor.session.revision(),
        revision,
        "the scene is unchanged"
    );
    assert!(!editor.session.is_dirty());

    let own = "{ \"diagnostics.globals\": [\"love\"] }\n";
    std::fs::write(root.join(".luarc.json"), own).unwrap();
    let args = guards(&editor);
    let refused = call(&mut editor, args);
    assert_eq!(refused["error"]["code"], "file_not_ours", "{refused}");
    assert_eq!(
        std::fs::read_to_string(root.join(".luarc.json")).unwrap(),
        own
    );
    let stale = call(
        &mut editor,
        json!({"expected_session_token":"other", "expected_revision":"0"}),
    );
    assert_eq!(stale["error"]["code"], "stale_session", "{stale}");
    let mut args = guards(&editor);
    args["replace"] = json!(true);
    let extra = call(&mut editor, args);
    assert_eq!(extra["ok"], false, "{extra}");
    std::fs::remove_dir_all(&root).unwrap();
}
