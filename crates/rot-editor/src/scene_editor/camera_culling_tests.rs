//! A Camera's Culling Layers in the Inspector and through
//! `scene_components_edit`: one tick per named layer, each change one Undo
//! step that survives save and reopen, and a replace that omits the field
//! keeps it.
use super::Rig;
use crate::scene_editor::component_inspector::AddComponent;
use crate::scene_editor::component_workspace::component_camera::culling_tick;
use crate::strings::Text;
use crate::workspace::Action;
use eframe::egui;
use rot_scene::component_scene::{Component, ComponentSession};
use serde_json::json;

const WEAPON: u8 = 3;

fn camera_rig() -> Rig {
    let mut rig = Rig::new(|scene| {
        scene.objects[0]
            .components
            .push(AddComponent::Camera.instance("minimap-camera".into()));
    });
    let observed = rig.editor.observed_physics().unwrap();
    let before = rig.editor.physics_settings.clone();
    let mut after = before.clone();
    after.set_layer_name(WEAPON, Some("Weapon".into())).unwrap();
    rig.editor
        .publish_physics_edit(&observed, &before, after, Text::PhysicsLayers)
        .unwrap();
    rig.frame(vec![]);
    rig.frame(vec![]);
    rig
}

fn hidden(rig: &Rig) -> u32 {
    match &rig.editor.session.scene().objects[0].components[0].kind {
        Component::Camera { hidden_layers, .. } => *hidden_layers,
        _ => unreachable!(),
    }
}

fn press(rig: &mut Rig, layer: u8) {
    let id = culling_tick(&rig.ctx, layer).expect("the tick was drawn");
    rig.ctx.memory_mut(|memory| memory.request_focus(id));
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
}

#[test]
fn a_tick_per_named_layer_and_each_change_is_one_undo_step_that_survives_reopening() {
    let mut rig = camera_rig();
    assert!(culling_tick(&rig.ctx, 0).is_some(), "Default is listed");
    assert!(culling_tick(&rig.ctx, WEAPON).is_some(), "Weapon is listed");
    assert!(culling_tick(&rig.ctx, 5).is_none(), "unnamed slots are not");
    let named = rig.editor.session.history_position();
    let before = rig.editor.session.scene().clone();
    assert_eq!(hidden(&rig), 0);

    press(&mut rig, WEAPON);
    assert_eq!(hidden(&rig), 1 << WEAPON);
    let steps = rig.editor.session.history_position();
    assert_eq!(steps.0, named.0 + 1);
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::CameraCullingLayers.plain())
    );
    let unticked = rig.editor.session.scene().clone();

    press(&mut rig, 0);
    assert_eq!(hidden(&rig), 1 << WEAPON | 1);

    assert!(rig.editor.save());
    let saved = std::fs::read_to_string(&rig.editor.path).unwrap();
    assert!(saved.contains("\"hidden_layers\": 9"), "{saved}");
    assert_eq!(
        ComponentSession::open(&rig.editor.path).unwrap().scene(),
        rig.editor.session.scene()
    );
    for expected in [&unticked, &before] {
        rig.editor.command(Action::Undo);
        assert_eq!(rig.editor.session.scene(), expected);
    }
    // Drawing every layer again writes nothing.
    assert!(rig.editor.save());
    let saved = std::fs::read_to_string(&rig.editor.path).unwrap();
    assert!(!saved.contains("hidden_layers"), "{saved}");
}

#[test]
fn a_replace_without_hidden_layers_keeps_them_and_naming_them_sets_them() {
    let mut rig = camera_rig();
    press(&mut rig, WEAPON);
    assert_eq!(hidden(&rig), 1 << WEAPON);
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
    let view = json!({"type":"transform_perspective","vertical_fov_degrees":50.0});
    let reply = edit(
        &mut rig,
        json!({"id":"minimap-camera","enabled":true,"type":"camera","view":view}),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(hidden(&rig), 1 << WEAPON, "kept when omitted");
    let reply = edit(
        &mut rig,
        json!({"id":"minimap-camera","enabled":true,"type":"camera","view":view,"hidden_layers":1}),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(hidden(&rig), 1, "set when named");
}
