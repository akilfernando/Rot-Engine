//! Navigation Obstacles through `scene_components_edit`: added, edited and
//! undone, as an AI app would.
use super::*;
use rot_scene::component_scene::{Component, ComponentScene};
use rot_scene::navigation::{NavObstacle, ObstacleShape};
use serde_json::{json, Value};

fn editor() -> (tempfile::TempDir, ComponentWorkspace) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("scene.json");
    let scene = ComponentScene::from_legacy(
        &rot_scene::Session::new(rot_scene::Scene::empty("obstacles")).unwrap(),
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

fn edit(operation: &str, object: &str, fields: Value) -> Value {
    let mut component =
        json!({"id":format!("{object}-obstacle"), "enabled":true, "type":"nav_obstacle"});
    for (key, value) in fields.as_object().unwrap() {
        component[key] = value.clone();
    }
    json!({"edits":[{"operation":operation, "object_id":object, "component":component}]})
}

fn found(editor: &ComponentWorkspace, object: &str) -> Option<NavObstacle> {
    let id = format!("{object}-obstacle");
    editor
        .session
        .scene()
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .find_map(|component| match &component.kind {
            Component::NavObstacle(obstacle) if component.id == id => Some(obstacle.clone()),
            _ => None,
        })
}

#[test]
fn mcp_adds_edits_and_undoes_a_navigation_obstacle() {
    let (_directory, mut editor) = editor();
    for (id, name) in [("gate", "Gate"), ("walker", "Walker")] {
        let created = call(
            &mut editor,
            "scene_create",
            json!({"object_id":id, "name":name}),
        );
        assert_eq!(created["ok"], true, "{created}");
    }
    let agent = call(
        &mut editor,
        "scene_components_edit",
        json!({"edits":[{"operation":"add", "object_id":"walker", "component":{
            "id":"walker-nav", "enabled":true, "type":"nav_agent"}}]}),
    );
    assert_eq!(agent["ok"], true, "{agent}");

    // Out of range, an unknown shape, an unknown field, or beside a Nav
    // Agent: refused, and nothing is written.
    let revision = editor.session.revision();
    for (object, bad) in [
        ("gate", json!({"radius":0})),
        ("gate", json!({"move_threshold":-1})),
        ("gate", json!({"size":[1, 0, 1]})),
        ("gate", json!({"shape":"sphere"})),
        ("gate", json!({"cost":2})),
        ("walker", json!({})),
    ] {
        let refused = call(
            &mut editor,
            "scene_components_edit",
            edit("add", object, bad.clone()),
        );
        assert_eq!(refused["ok"], false, "{object} {bad}: {refused}");
    }
    assert_eq!(editor.session.revision(), revision);

    let added = call(
        &mut editor,
        "scene_components_edit",
        edit("add", "gate", json!({"size":[0.6, 2, 6]})),
    );
    assert_eq!(added["ok"], true, "{added}");
    let gate = found(&editor, "gate").expect("the obstacle is on the gate");
    assert_eq!(gate.size, [0.6, 2.0, 6.0]);
    assert_eq!(
        (gate.shape, gate.move_threshold),
        (ObstacleShape::Box, 0.1),
        "omitted fields take their defaults"
    );

    // Inspection lists it with its fields.
    let listed = editor.ai_command(
        "session",
        "scene_components_inspect",
        &json!({"object_id":"gate"}),
    );
    assert!(listed.to_string().contains("\"nav_obstacle\""), "{listed}");

    let edited = call(
        &mut editor,
        "scene_components_edit",
        edit(
            "replace",
            "gate",
            json!({"shape":"cylinder", "radius":0.75, "height":1.5, "move_threshold":0.25}),
        ),
    );
    assert_eq!(edited["ok"], true, "{edited}");
    let gate = found(&editor, "gate").unwrap();
    assert_eq!(
        (gate.shape, gate.radius, gate.height, gate.move_threshold),
        (ObstacleShape::Cylinder, 0.75, 1.5, 0.25)
    );

    assert!(editor.history_step(editor.session.revision(), true).is_ok());
    assert_eq!(
        found(&editor, "gate").unwrap().shape,
        ObstacleShape::Box,
        "Undo restores the box"
    );
    assert!(editor.history_step(editor.session.revision(), true).is_ok());
    assert!(
        found(&editor, "gate").is_none(),
        "Undo removes the obstacle"
    );
}
