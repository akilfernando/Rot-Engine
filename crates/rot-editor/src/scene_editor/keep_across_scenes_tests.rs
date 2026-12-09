//! Keep Across Scenes: added from the Add Component list and through
//! `scene_components_edit`, and taken away again by Undo.
use super::*;
use rot_scene::component_scene::{Component, ComponentScene};
use serde_json::{json, Value};

fn editor() -> (tempfile::TempDir, ComponentWorkspace) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("scene.json");
    let scene = ComponentScene::from_legacy(
        &rot_scene::Session::new(rot_scene::Scene::empty("kept")).unwrap(),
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

fn kept(editor: &ComponentWorkspace) -> usize {
    editor
        .session
        .scene()
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .filter(|component| matches!(component.kind, Component::KeepAcrossScenes))
        .count()
}

#[test]
fn keep_across_scenes_adds_from_the_list_and_through_mcp_and_undo_removes_it() {
    let (_directory, mut editor) = editor();
    editor.command(Action::CreateEmpty);
    editor.add_component(component_inspector::AddComponent::KeepAcrossScenes);
    assert_eq!(kept(&editor), 1);
    assert!(editor.history_step(editor.session.revision(), true).is_ok());
    assert_eq!(kept(&editor), 0, "Undo removes the component");

    let created = call(
        &mut editor,
        "scene_create",
        json!({"object_id":"score", "name":"Score Keeper"}),
    );
    assert_eq!(created["ok"], true, "{created}");
    let added = call(
        &mut editor,
        "scene_components_edit",
        json!({"edits":[{"operation":"add", "object_id":"score",
            "component":{"id":"score-keep", "enabled":true, "type":"keep_across_scenes"}}]}),
    );
    assert_eq!(added["ok"], true, "{added}");
    assert_eq!(kept(&editor), 1);
    let listed = editor
        .ai_command(
            "session",
            "scene_components_inspect",
            &json!({"object_id":"score"}),
        )
        .to_string();
    assert!(listed.contains("\"keep_across_scenes\""), "{listed}");
    assert!(editor.history_step(editor.session.revision(), true).is_ok());
    assert_eq!(kept(&editor), 0);
}
