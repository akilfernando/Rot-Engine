//! A Target Group through MCP: `scene_components_edit` adds the group and
//! a camera that fits it inside a box, both read back, bad values and a
//! refused owner write nothing, and Undo takes each step away.
use super::*;
use rot_scene::component_scene::ComponentScene;
use serde_json::{json, Value};

fn editor() -> (tempfile::TempDir, ComponentWorkspace) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("scene.json");
    let scene = ComponentScene::from_legacy(
        &rot_scene::Session::new(rot_scene::Scene::empty("pair")).unwrap(),
    )
    .unwrap();
    scene.save_new(&path).unwrap();
    let editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    (directory, editor)
}

fn call(editor: &mut ComponentWorkspace, op: &str, mut args: Value) -> Value {
    args["expected_session_token"] = json!("session");
    args["expected_revision"] = json!(editor.session.revision().to_string());
    editor.ai_command("session", op, &args)
}

fn create(editor: &mut ComponentWorkspace, args: Value) {
    let reply = call(editor, "scene_create", args);
    assert_eq!(reply["ok"], true, "{reply}");
}

fn edit(editor: &mut ComponentWorkspace, object: &str, operation: &str, component: Value) -> Value {
    call(
        editor,
        "scene_components_edit",
        json!({"edits":[{"operation":operation,"object_id":object,"component":component}]}),
    )
}

fn group(members: Value) -> Value {
    json!({"id":"pair-group","enabled":true,"type":"target_group","members":members})
}

#[test]
fn mcp_adds_a_group_and_a_camera_that_fits_it_inside_a_box_and_undo_takes_each_away() {
    let (_directory, mut editor) = editor();
    for id in ["left", "right", "pair", "arena"] {
        create(&mut editor, json!({"object_id":id,"name":id}));
    }
    create(
        &mut editor,
        json!({"object_id":"child","name":"child","parent_id":"pair"}),
    );
    create(&mut editor, json!({"object_id":"view","name":"View"}));
    let empty = editor.session.scene().clone();

    let revision = editor.session.revision();
    for (object, bad) in [
        ("pair", group(json!([{"object":"left","weight":101.0}]))),
        ("pair", group(json!([{"object":"left"},{"object":"left"}]))),
        ("pair", group(json!([{"object":"pair"}]))),
        ("pair", group(json!([{"object":"left","speed":1.0}]))),
        ("child", group(json!([{"object":"left"}]))),
    ] {
        let refused = edit(&mut editor, object, "add", bad.clone());
        assert_eq!(refused["ok"], false, "{object} {bad}: {refused}");
    }
    assert_eq!(
        editor.session.revision(),
        revision,
        "refusals write nothing"
    );
    let added = edit(
        &mut editor,
        "pair",
        "add",
        group(json!([{"object":"left"},{"object":"right","weight":2.0,"radius":0.5}])),
    );
    assert_eq!(added["ok"], true, "{added}");
    let with_group = editor.session.scene().clone();

    let camera = |fit: Value| {
        json!({"id":"view-camera","enabled":true,"type":"camera",
            "view":{"type":"transform_orthographic","vertical_size":6.0,"aspect_ratio":1.5,
                "clip":{"near":0.1,"far":100.0},
                "follow":{"target":"pair","fit":fit},
                "confine":{"object":"arena","size":[40.0,20.0,40.0]}}})
    };
    let revision = editor.session.revision();
    for bad in [
        json!({"min":8.0,"max":4.0}),
        json!({"min":4.0,"max":30.0,"damping":11.0}),
        json!({"min":4.0,"max":30.0,"zoom":1.0}),
    ] {
        let refused = edit(&mut editor, "view", "add", camera(bad.clone()));
        assert_eq!(refused["ok"], false, "{bad}: {refused}");
    }
    assert_eq!(
        editor.session.revision(),
        revision,
        "refusals write nothing"
    );
    let added = edit(
        &mut editor,
        "view",
        "add",
        camera(json!({"min":4.0,"max":30.0,"margin":1.0,"damping":0.5})),
    );
    assert_eq!(added["ok"], true, "{added}");

    let read = editor.ai_command(
        "session",
        "scene_components_inspect",
        &json!({"object_id":"pair","component_id":"pair-group"}),
    );
    assert!(
        read.to_string().contains(
            r#""members":[{"object":"left"},{"object":"right","radius":0.5,"weight":2.0}]"#
        ),
        "{read}"
    );
    let read = editor
        .ai_command(
            "session",
            "scene_components_inspect",
            &json!({"object_id":"view","component_id":"view-camera"}),
        )
        .to_string();
    assert!(
        read.contains(r#""fit":{"damping":0.5,"margin":1.0,"max":30.0,"min":4.0}"#)
            && read.contains(r#""confine":{"object":"arena","size":[40.0,20.0,40.0]}"#),
        "{read}"
    );

    // Deleting the box's object while the camera names it is refused.
    let named = editor.session.scene().clone();
    let revision = editor.session.revision();
    let error = editor
        .session
        .remove_subtree(revision, "arena")
        .unwrap_err()
        .to_string();
    assert!(error.contains("Confine To"), "{error}");
    assert_eq!(editor.session.scene(), &named);

    assert!(editor.history_step(editor.session.revision(), true).is_ok());
    assert_eq!(
        editor.session.scene(),
        &with_group,
        "Undo takes the camera away"
    );
    assert!(editor.history_step(editor.session.revision(), true).is_ok());
    assert_eq!(editor.session.scene(), &empty, "Undo takes the group away");
}
