//! A Camera Area in the Inspector and through `scene_components_edit`: the
//! Camera and Target pickers, the blend rows, one Undo step per edit that
//! survives save and reopen, and refusals for a missing camera or a target
//! together with a tag.
use super::Rig;
use crate::scene_editor::component_field;
use crate::scene_editor::component_inspector::AddComponent;
use crate::strings::Text;
use crate::workspace::Action;
use eframe::egui;
use rot_scene::camera_area::CameraArea;
use rot_scene::component_scene::{Component, ComponentSession};
use serde_json::json;

/// The first object holds the area; the second a camera.
fn area_rig() -> Rig {
    Rig::new(|scene| {
        scene.objects[0]
            .components
            .push(AddComponent::CameraArea.instance("room-area".into()));
        scene.objects[1]
            .components
            .push(AddComponent::Camera.instance("room-camera".into()));
    })
}

fn area(rig: &Rig) -> CameraArea {
    match &rig.editor.session.scene().objects[0].components[0].kind {
        Component::CameraArea(area) => area.clone(),
        _ => unreachable!(),
    }
}

fn focus(rig: &mut Rig, id: Option<egui::Id>) {
    rig.ctx
        .memory_mut(|memory| memory.request_focus(id.expect("drawn")));
}

fn pick(rig: &mut Rig, field: Text, name: &str) {
    focus(rig, component_field::test_field(&rig.ctx, field));
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    let label = format!("{}/{name}", field.plain());
    let item = crate::scene_editor::component_camera_area::test_item(&rig.ctx, &label);
    focus(rig, item);
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
}

#[test]
fn camera_target_and_blend_rows_are_one_undo_step_each_and_survive_reopening() {
    let mut rig = area_rig();
    let before = rig.editor.session.scene().clone();
    let camera_name = before.objects[1].name.clone();
    let target_name = before.objects[2].name.clone();
    let target_id = before.objects[2].id.clone();
    let steps = |rig: &Rig, count, label: Text| {
        assert_eq!(rig.editor.session.history_position(), (count, count));
        assert_eq!(rig.editor.session.history_label(true), Some(label.plain()));
    };

    pick(&mut rig, Text::CameraAreaCamera, &camera_name);
    assert_eq!(area(&rig).camera.as_deref(), Some("room-camera"));
    steps(&rig, 1, Text::CameraAreaCamera);
    let with_camera = rig.editor.session.scene().clone();

    pick(&mut rig, Text::CameraAreaTarget, &target_name);
    assert_eq!(area(&rig).target.as_deref(), Some(target_id.as_str()));
    assert_eq!(area(&rig).tag, None);
    steps(&rig, 2, Text::CameraAreaTarget);
    let targeted = rig.editor.session.scene().clone();

    rig.type_in(Text::CameraAreaBlendIn, "2");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert_eq!(area(&rig).blend_in, 2.0);
    steps(&rig, 3, Text::CameraAreaBlendIn);

    assert!(rig.editor.save());
    let saved = std::fs::read_to_string(&rig.editor.path).unwrap();
    assert!(saved.contains("\"camera_area\""), "{saved}");
    assert_eq!(
        ComponentSession::open(&rig.editor.path).unwrap().scene(),
        rig.editor.session.scene()
    );
    for expected in [&targeted, &with_camera, &before] {
        rig.editor.command(Action::Undo);
        assert_eq!(rig.editor.session.scene(), expected);
    }
}

#[test]
fn edits_through_mcp_are_checked_against_the_scene() {
    let mut rig = area_rig();
    let object = rig.editor.session.scene().objects[0].id.clone();
    let edit = |rig: &mut Rig, component: serde_json::Value| {
        let revision = rig.editor.session.revision().to_string();
        rig.editor.ai_command(
            "scene",
            "scene_components_edit",
            &json!({
                "expected_session_token":"scene","expected_revision":revision,
                "edits":[{"operation":"replace","object_id":object,"component":component}]
            }),
        )
    };
    let area_json = |fields: serde_json::Value| {
        let mut component = json!({"id":"room-area","enabled":true,"type":"camera_area"});
        component
            .as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        component
    };
    let before = rig.editor.session.scene().clone();
    for refused in [
        json!({"camera":"no-such-camera","tag":"player"}),
        json!({"camera":"room-camera","target":"left","tag":"player"}),
        json!({"camera":"room-camera","blend_in":31.0}),
    ] {
        let reply = edit(&mut rig, area_json(refused.clone()));
        assert_eq!(reply["ok"], false, "{refused}: {reply}");
        assert_eq!(rig.editor.session.scene(), &before);
    }
    let reply = edit(
        &mut rig,
        area_json(json!({"camera":"room-camera","tag":"player","priority":4,"size":[6.0,3.0,6.0]})),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    let area = area(&rig);
    assert_eq!(area.camera.as_deref(), Some("room-camera"));
    assert_eq!(area.tag.as_deref(), Some("player"));
    assert_eq!((area.priority, area.size), (4, [6.0, 3.0, 6.0]));
    // Deleting the camera the area shows is refused.
    let kept = rig.editor.session.scene().clone();
    let holder = kept.objects[1].id.clone();
    let revision = rig.editor.session.revision();
    let error = rig
        .editor
        .session
        .remove_subtree(revision, &holder)
        .unwrap_err()
        .to_string();
    assert!(error.contains("Camera Area room-area camera"), "{error}");
    assert_eq!(rig.editor.session.scene(), &kept);
}
