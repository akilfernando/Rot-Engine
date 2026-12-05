use super::*;
use rot_scene::component_scene::{Component, ComponentScene};
use serde_json::{json, Value};

fn editor() -> (tempfile::TempDir, ComponentWorkspace) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("scene.json");
    let scene = ComponentScene::from_legacy(
        &rot_scene::Session::new(rot_scene::Scene::empty("areas")).unwrap(),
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

fn area(cost: Value) -> Value {
    json!({"edits":[{"operation":"add", "object_id":"mud", "component":{
        "id":"mud-area", "enabled":true, "type":"nav_area",
        "size":[4, 1, 6], "cost":cost}}]})
}

#[test]
fn mcp_adds_a_navigation_area_and_undo_takes_it_away() {
    let (_directory, mut editor) = editor();
    let created = call(
        &mut editor,
        "scene_create",
        json!({"object_id":"mud", "name":"Mud"}),
    );
    assert_eq!(created["ok"], true, "{created}");
    // A cost out of range or a field the area does not have writes nothing.
    let revision = editor.session.revision();
    for bad in [json!(0.05), json!(101), json!("4")] {
        let refused = call(&mut editor, "scene_components_edit", area(bad.clone()));
        assert_eq!(refused["ok"], false, "{bad}: {refused}");
    }
    let mut unknown = area(json!(4));
    unknown["edits"][0]["component"]["speed"] = json!(2);
    assert_eq!(
        call(&mut editor, "scene_components_edit", unknown)["ok"],
        false
    );
    assert_eq!(editor.session.revision(), revision);

    let added = call(&mut editor, "scene_components_edit", area(json!(4)));
    assert_eq!(added["ok"], true, "{added}");
    let found = |editor: &ComponentWorkspace| {
        editor.session.scene().objects[0]
            .components
            .iter()
            .find_map(|component| match &component.kind {
                Component::NavArea(area) if component.id == "mud-area" => Some(area.clone()),
                _ => None,
            })
    };
    let added = found(&editor).expect("the area is on the object");
    assert_eq!(
        (added.size, added.cost, added.blocked),
        ([4.0, 1.0, 6.0], 4.0, false)
    );
    assert_eq!(added.center, [0.0; 3], "omitted fields take their defaults");

    // Inspection lists it with its fields.
    let listed = editor.ai_command(
        "session",
        "scene_components_inspect",
        &json!({"object_id":"mud"}),
    );
    assert!(listed.to_string().contains("\"nav_area\""), "{listed}");

    assert!(editor.history_step(editor.session.revision(), true).is_ok());
    assert!(found(&editor).is_none(), "Undo removes the area");
}
