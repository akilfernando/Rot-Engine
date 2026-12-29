//! A Path and a camera on it through MCP: `scene_create` makes the path
//! object and its points, `scene_components_edit` adds the Path and puts a
//! camera on it, both read back, bad values write nothing, and Undo takes
//! each step away.
use super::*;
use rot_scene::component_scene::{CameraView, Component, ComponentScene};
use serde_json::{json, Value};

fn editor() -> (tempfile::TempDir, ComponentWorkspace) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("scene.json");
    let scene = ComponentScene::from_legacy(
        &rot_scene::Session::new(rot_scene::Scene::empty("rails")).unwrap(),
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

fn at(translation: [f64; 3]) -> Value {
    json!({"translation":translation,"rotation":[0,0,0],"scale":[1,1,1]})
}

fn camera(path: Value) -> Value {
    json!({"id":"dolly-camera","enabled":true,"type":"camera",
        "view":{"type":"transform_perspective","vertical_fov_degrees":50.0,"path":path}})
}

#[test]
fn mcp_adds_a_path_puts_a_camera_on_it_and_undo_takes_each_away() {
    let (_directory, mut editor) = editor();
    create(&mut editor, json!({"object_id":"rail","name":"Rail"}));
    for (id, x) in [("rail-a", -4.0), ("rail-b", 0.0), ("rail-c", 4.0)] {
        create(
            &mut editor,
            json!({"object_id":id,"name":id,"parent_id":"rail","transform":at([x, 2.0, 0.0])}),
        );
    }
    create(
        &mut editor,
        json!({"object_id":"dolly","name":"Dolly","transform":at([0.0, 9.0, 9.0])}),
    );
    let empty = editor.session.scene().clone();

    let revision = editor.session.revision();
    for bad in [
        json!({"id":"rail-path","enabled":true,"type":"path","smooth":"yes"}),
        json!({"id":"rail-path","enabled":true,"type":"path","points":[]}),
    ] {
        let refused = edit(&mut editor, "rail", "add", bad.clone());
        assert_eq!(refused["ok"], false, "{bad}: {refused}");
    }
    let added = edit(
        &mut editor,
        "rail",
        "add",
        json!({"id":"rail-path","enabled":true,"type":"path","smooth":false}),
    );
    assert_eq!(added["ok"], true, "{added}");
    assert_ne!(editor.session.revision(), revision);
    let with_path = editor.session.scene().clone();

    let revision = editor.session.revision();
    for bad in [
        json!({"object":"rail","damping":11.0}),
        json!({"object":"rail","position":2.0e6}),
        json!({"object":"bad id!"}),
        json!({"object":"rail","speed":1.0}),
    ] {
        let refused = edit(&mut editor, "dolly", "add", camera(bad.clone()));
        assert_eq!(refused["ok"], false, "{bad}: {refused}");
    }
    assert_eq!(
        editor.session.revision(),
        revision,
        "refusals write nothing"
    );
    let added = edit(
        &mut editor,
        "dolly",
        "add",
        camera(json!({"object":"rail","position":6.0})),
    );
    assert_eq!(added["ok"], true, "{added}");

    let read = editor.ai_command(
        "session",
        "scene_components_inspect",
        &json!({"object_id":"rail","component_id":"rail-path"}),
    );
    assert!(
        read.to_string().contains(r#""type":"path""#)
            && read.to_string().contains(r#""smooth":false"#),
        "{read}"
    );
    let read = editor.ai_command(
        "session",
        "scene_components_inspect",
        &json!({"object_id":"dolly","component_id":"dolly-camera"}),
    );
    assert!(
        read.to_string()
            .contains(r#""path":{"object":"rail","position":6.0}"#),
        "{read}"
    );
    let scene = editor.session.scene();
    let lens = scene
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .find_map(|component| match &component.kind {
            Component::Camera {
                view: CameraView::Transform(lens),
                ..
            } => lens.path().cloned(),
            _ => None,
        })
        .expect("the camera has a path");
    assert_eq!((lens.object.as_str(), lens.position), ("rail", 6.0));

    // Stopped, the camera sits six units along the rail, facing along it.
    let mut engine = rot_behavior::Engine::new(rot_behavior::Limits::default()).unwrap();
    let mut stopped = scene.clone();
    stopped.gameplay_camera = Some("dolly-camera".into());
    let runtime = engine.reset_component(&stopped, 0).unwrap();
    let pose = runtime.transform_camera().unwrap();
    assert_eq!(pose.eye.map(|v| (v * 1e4).round() / 1e4), [2.0, 2.0, 0.0]);
    assert!((pose.forward[0] - 1.0).abs() < 1e-5, "{:?}", pose.forward);

    assert!(editor.history_step(editor.session.revision(), true).is_ok());
    assert_eq!(
        editor.session.scene(),
        &with_path,
        "Undo takes the camera away"
    );
    assert!(editor.history_step(editor.session.revision(), true).is_ok());
    assert_eq!(editor.session.scene(), &empty, "Undo takes the Path away");
}
