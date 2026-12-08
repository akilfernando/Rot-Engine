//! Post Process Volumes through `scene_components_edit`: a bad override is
//! refused by name and writes nothing, and Undo takes the volume away.
use super::*;
use rot_scene::component_scene::{Component, ComponentScene};
use serde_json::{json, Value};

fn editor() -> (tempfile::TempDir, ComponentWorkspace) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("scene.json");
    let scene = ComponentScene::from_legacy(
        &rot_scene::Session::new(rot_scene::Scene::empty("volumes")).unwrap(),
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

fn add(fields: Value) -> Value {
    let mut component = json!({"id":"cellar-look", "enabled":true, "type":"post_process_volume"});
    for (key, value) in fields.as_object().unwrap() {
        component[key] = value.clone();
    }
    json!({"edits":[{"operation":"add", "object_id":"cellar", "component":component}]})
}

fn found(editor: &ComponentWorkspace) -> Option<rot_scene::post_volume::PostProcessVolume> {
    editor.session.scene().objects[0]
        .components
        .iter()
        .find_map(|component| match &component.kind {
            Component::PostProcessVolume(volume) if component.id == "cellar-look" => {
                Some(volume.clone())
            }
            _ => None,
        })
}

#[test]
fn mcp_adds_a_post_process_volume_refuses_bad_overrides_by_name_and_undo_removes_it() {
    let (_directory, mut editor) = editor();
    let created = call(
        &mut editor,
        "scene_create",
        json!({"object_id":"cellar", "name":"Cellar"}),
    );
    assert_eq!(created["ok"], true, "{created}");
    let revision = editor.session.revision();
    for (bad, name) in [
        (
            json!({"overrides": {"grading": {"saturaton": 0.2}}}),
            "grading.saturaton",
        ),
        (
            json!({"overrides": {"grading": {"saturation": 5}}}),
            "grading.saturation",
        ),
        (
            json!({"overrides": {"anti_aliasing": "fxaa"}}),
            "anti_aliasing",
        ),
        (
            json!({"overrides": {"bloom": {"enabled": "yes"}}}),
            "bloom.enabled",
        ),
        (json!({"weight": 2}), "weight"),
    ] {
        let refused = call(&mut editor, "scene_components_edit", add(bad.clone()));
        assert_eq!(refused["ok"], false, "{bad}: {refused}");
        assert!(
            refused["error"].to_string().contains(name),
            "{bad}: {}",
            refused["error"]
        );
    }
    assert_eq!(
        editor.session.revision(),
        revision,
        "refusals write nothing"
    );
    assert!(found(&editor).is_none());

    let added = call(
        &mut editor,
        "scene_components_edit",
        add(json!({"size": [6, 3, 6], "priority": 2,
            "overrides": {"grading": {"saturation": 0.2}, "bloom": {"enabled": true}}})),
    );
    assert_eq!(added["ok"], true, "{added}");
    let volume = found(&editor).expect("the volume is on the object");
    assert_eq!((volume.size, volume.priority), ([6.0, 3.0, 6.0], 2));
    assert_eq!(volume.weight, 1.0, "omitted fields take defaults");
    assert_eq!(volume.overrides.iter().count(), 2);

    let listed = editor.ai_command(
        "session",
        "scene_components_inspect",
        &json!({"object_id":"cellar"}),
    );
    let listed = listed.to_string();
    assert!(listed.contains("\"post_process_volume\""), "{listed}");
    assert!(editor.history_step(editor.session.revision(), true).is_ok());
    assert!(found(&editor).is_none(), "Undo removes the volume");
}
