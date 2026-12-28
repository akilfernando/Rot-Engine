//! A Force Volume in the Inspector and through `scene_components_edit`:
//! each field is one Undo step that survives save and reopen, and MCP
//! writes and reads it back and refuses values out of range.
use super::Rig;
use crate::scene_editor::component_field;
use crate::scene_editor::component_inspector::AddComponent;
use crate::strings::Text;
use crate::workspace::Action;
use eframe::egui;
use rot_scene::component_scene::{Component, ComponentSession};
use rot_scene::force_volume::ForceVolume;
use serde_json::json;

fn volume_rig() -> Rig {
    Rig::new(|scene| {
        scene.objects[0]
            .components
            .push(AddComponent::ForceVolume.instance("fan".into()));
    })
}

fn volume(rig: &Rig) -> ForceVolume {
    match &rig.editor.session.scene().objects[0].components[0].kind {
        Component::ForceVolume(volume) => volume.clone(),
        _ => unreachable!(),
    }
}

#[test]
fn each_field_is_one_undo_step_and_survives_reopening() {
    let mut rig = volume_rig();
    let mut scenes = vec![rig.editor.session.scene().clone()];
    let steps = |rig: &Rig, count, label: Text| {
        assert_eq!(rig.editor.session.history_position(), (count, count));
        assert_eq!(rig.editor.session.history_label(true), Some(label.plain()));
    };
    // A vector row's last field is Z.
    for (count, (field, typed)) in [
        (Text::ComponentSize, "3"),
        (Text::ForceVolumeForce, "-4"),
        (Text::ForceVolumeFalloff, "0.5"),
        (Text::ForceVolumeDrag, "2"),
    ]
    .into_iter()
    .enumerate()
    {
        rig.type_in(field, typed);
        rig.key(egui::Key::Enter);
        rig.frame(vec![]);
        steps(&rig, count + 1, field);
        scenes.push(rig.editor.session.scene().clone());
    }
    let id = component_field::test_field(&rig.ctx, Text::ForceVolumeAcceleration)
        .expect("Force Is Acceleration is drawn");
    rig.ctx.memory_mut(|memory| memory.request_focus(id));
    rig.frame(vec![]);
    rig.key(egui::Key::Space);
    rig.frame(vec![]);
    steps(&rig, 5, Text::ForceVolumeAcceleration);
    let edited = volume(&rig);
    assert_eq!(
        edited,
        ForceVolume {
            size: [2.0, 2.0, 3.0],
            force: [0.0, 10.0, -4.0],
            force_is_acceleration: false,
            falloff: 0.5,
            drag: 2.0,
        }
    );

    assert!(rig.editor.save());
    let saved = std::fs::read_to_string(&rig.editor.path).unwrap();
    assert!(saved.contains("\"force_volume\""), "{saved}");
    assert_eq!(
        ComponentSession::open(&rig.editor.path).unwrap().scene(),
        rig.editor.session.scene()
    );
    for expected in scenes.iter().rev() {
        rig.editor.command(Action::Undo);
        assert_eq!(rig.editor.session.scene(), expected);
    }
}

#[test]
fn mcp_writes_a_volume_reads_it_back_and_refuses_values_out_of_range() {
    let mut rig = volume_rig();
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
    let fan = |fields: serde_json::Value| {
        let mut component = json!({"id":"fan","enabled":true,"type":"force_volume"});
        component
            .as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        component
    };
    let before = rig.editor.session.scene().clone();
    for refused in [
        json!({"drag":-1.0}),
        json!({"falloff":1.5}),
        json!({"size":[0.0,1.0,1.0]}),
        json!({"force":[2.0e6,0.0,0.0]}),
        json!({"strength":3.0}),
    ] {
        let reply = edit(&mut rig, fan(refused.clone()));
        assert_eq!(reply["ok"], false, "{refused}: {reply}");
        assert_eq!(rig.editor.session.scene(), &before);
    }
    let reply = edit(
        &mut rig,
        fan(
            json!({"size":[6.0,2.0,3.0],"force":[8.0,0.0,0.0],"force_is_acceleration":false,"falloff":0.25,"drag":0.5}),
        ),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(
        volume(&rig),
        ForceVolume {
            size: [6.0, 2.0, 3.0],
            force: [8.0, 0.0, 0.0],
            force_is_acceleration: false,
            falloff: 0.25,
            drag: 0.5,
        }
    );
    let read = rig.editor.ai_command(
        "scene",
        "scene_components_inspect",
        &json!({"object_id":object,"component_id":"fan"}),
    );
    let text = read.to_string();
    assert!(
        text.contains("\"force_volume\"") && text.contains("\"force_is_acceleration\":false"),
        "{read}"
    );
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &before, "one Undo step");
}
