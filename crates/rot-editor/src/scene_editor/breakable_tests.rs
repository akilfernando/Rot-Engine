//! A Breakable and a Joint's break limits in the Inspector and through
//! `scene_components_edit`: each field is one Undo step that survives save
//! and reopen, and MCP refuses values out of range.
use super::Rig;
use crate::scene_editor::component_field;
use crate::scene_editor::component_inspector::AddComponent;
use crate::strings::Text;
use crate::workspace::Action;
use eframe::egui;
use rot_scene::breakable::{Breakable, DEFAULT_JOINT_LIMIT};
use rot_scene::component_scene::{Component, ComponentSession};
use serde_json::json;

fn rig(add: AddComponent) -> Rig {
    Rig::new(|scene| {
        scene.objects[0]
            .components
            .push(add.instance("part".into()));
    })
}

fn part(rig: &Rig) -> &Component {
    &rig.editor.session.scene().objects[0]
        .components
        .iter()
        .find(|component| component.id == "part")
        .unwrap()
        .kind
}

fn tick(rig: &mut Rig, field: Text) {
    let id = component_field::test_field(&rig.ctx, field).expect("the box is drawn");
    tick_id(rig, id);
}

fn tick_id(rig: &mut Rig, id: egui::Id) {
    rig.ctx.memory_mut(|memory| memory.request_focus(id));
    rig.frame(vec![]);
    rig.key(egui::Key::Space);
    rig.frame(vec![]);
}

fn steps(rig: &Rig, count: usize, label: Text) {
    assert_eq!(rig.editor.session.history_position(), (count, count));
    assert_eq!(rig.editor.session.history_label(true), Some(label.plain()));
}

fn undo_all(rig: &mut Rig, scenes: &[rot_scene::component_scene::ComponentScene]) {
    assert!(rig.editor.save());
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
fn a_breakable_s_fields_are_one_undo_step_each() {
    let mut rig = rig(AddComponent::Breakable);
    let mut scenes = vec![rig.editor.session.scene().clone()];
    for (count, (field, typed)) in [
        (Text::BreakableStrength, "25"),
        (Text::BreakablePiecesLast, "3"),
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
    tick(&mut rig, Text::BreakableCarrySpeed);
    steps(&rig, 3, Text::BreakableCarrySpeed);
    let Component::Breakable(breakable) = part(&rig) else {
        unreachable!();
    };
    assert_eq!(
        *breakable,
        Breakable {
            strength: 25.0,
            pieces: None,
            carry_speed: false,
            pieces_last: 3.0,
        }
    );
    undo_all(&mut rig, &scenes);
}

/// The box turns a limit on at its usual value and off again; the number
/// beside it is there only while it is on.
#[test]
fn a_joint_s_limits_turn_on_and_off() {
    let mut rig = rig(AddComponent::Joint);
    let limits = |rig: &Rig| match part(rig) {
        Component::Joint {
            break_force,
            break_torque,
            ..
        } => (*break_force, *break_torque),
        _ => unreachable!(),
    };
    let mut scenes = vec![rig.editor.session.scene().clone()];
    assert_eq!(limits(&rig), (None, None));
    // Once a limit is on, its name leads to the number.
    let force = component_field::test_field(&rig.ctx, Text::JointBreakForce).unwrap();
    tick(&mut rig, Text::JointBreakForce);
    steps(&rig, 1, Text::JointBreakForce);
    assert_eq!(limits(&rig), (Some(DEFAULT_JOINT_LIMIT), None));
    scenes.push(rig.editor.session.scene().clone());
    rig.type_in(Text::JointBreakForce, "60");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    steps(&rig, 2, Text::JointBreakForce);
    assert_eq!(limits(&rig), (Some(60.0), None));
    scenes.push(rig.editor.session.scene().clone());
    tick(&mut rig, Text::JointBreakTorque);
    assert_eq!(limits(&rig), (Some(60.0), Some(DEFAULT_JOINT_LIMIT)));
    scenes.push(rig.editor.session.scene().clone());
    tick_id(&mut rig, force);
    steps(&rig, 4, Text::JointBreakForce);
    assert_eq!(limits(&rig), (None, Some(DEFAULT_JOINT_LIMIT)));
    undo_all(&mut rig, &scenes);
}

#[test]
fn mcp_writes_a_breakable_and_refuses_values_out_of_range() {
    let mut rig = rig(AddComponent::Breakable);
    let object = rig.editor.session.scene().objects[0].id.clone();
    let before = rig.editor.session.scene().clone();
    let edit = |rig: &mut Rig, fields: serde_json::Value| {
        let mut component = json!({"id":"part","enabled":true,"type":"breakable"});
        component
            .as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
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
    for refused in [
        json!({"strength":-1.0}),
        json!({"pieces_last":3601.0}),
        json!({"pieces":""}),
        json!({"force":3.0}),
    ] {
        let reply = edit(&mut rig, refused.clone());
        assert_eq!(reply["ok"], false, "{refused}: {reply}");
        assert_eq!(rig.editor.session.scene(), &before);
    }
    let reply = edit(
        &mut rig,
        json!({"strength":4.0,"pieces":"asset-pieces","carry_speed":false,"pieces_last":2.0}),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    let Component::Breakable(breakable) = part(&rig) else {
        unreachable!();
    };
    assert_eq!(breakable.pieces.as_deref(), Some("asset-pieces"));
    assert_eq!(breakable.strength, 4.0);
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &before, "one Undo step");
}
