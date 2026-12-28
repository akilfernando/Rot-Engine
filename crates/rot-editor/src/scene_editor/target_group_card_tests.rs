//! The Target Group card in the Inspector: Add Member, a member's Object,
//! Weight and Remove Member are each one Undo step that survives save and
//! reopen, and the picker offers neither the group's own object nor another
//! member.
use super::Rig;
use crate::scene_editor::component_field;
use crate::scene_editor::component_inspector::AddComponent;
use crate::strings::Text;
use crate::workspace::Action;
use eframe::egui;
use rot_scene::component_scene::{Component, ComponentSession};
use rot_scene::target_group::TargetGroup;

/// The first object, a root, holds an empty Target Group; a fourth object
/// gives the picker a choice.
fn group_rig() -> Rig {
    Rig::new(|scene| {
        scene.objects[0].parent = None;
        scene.objects[0]
            .components
            .push(AddComponent::TargetGroup.instance("pair-group".into()));
        let mut fourth = scene.objects[2].clone();
        fourth.id = "fourth".into();
        fourth.name = "Fourth".into();
        fourth.components.clear();
        scene.objects.push(fourth);
    })
}

fn group(rig: &Rig) -> TargetGroup {
    match &rig.editor.session.scene().objects[0].components[0].kind {
        Component::TargetGroup(group) => group.clone(),
        _ => unreachable!(),
    }
}

fn press(rig: &mut Rig, field: Text) {
    let id = component_field::test_field(&rig.ctx, field)
        .unwrap_or_else(|| panic!("Missing {}", field.plain()));
    rig.ctx.memory_mut(|memory| memory.request_focus(id));
    rig.frame(vec![]);
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
}

#[test]
fn members_are_added_picked_weighed_and_removed_one_undo_step_each() {
    let mut rig = group_rig();
    let steps = |rig: &Rig, count, label: Text| {
        assert_eq!(rig.editor.session.history_position(), (count, count));
        assert_eq!(rig.editor.session.history_label(true), Some(label.plain()));
    };
    let objects = rig.editor.session.scene().objects.clone();
    let mut history = vec![rig.editor.session.scene().clone()];

    // Add Member takes the first object that is not the group's own.
    press(&mut rig, Text::TargetGroupAdd);
    assert_eq!(group(&rig).members.len(), 1);
    assert_eq!(group(&rig).members[0].object, objects[1].id);
    steps(&rig, 1, Text::TargetGroupAdd);
    history.push(rig.editor.session.scene().clone());

    press(&mut rig, Text::TargetGroupAdd);
    assert_eq!(group(&rig).members[1].object, objects[2].id);
    steps(&rig, 2, Text::TargetGroupAdd);
    history.push(rig.editor.session.scene().clone());

    // The last member's row: its Weight, then its Object.
    rig.type_in(Text::TargetGroupWeight, "3");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert_eq!(group(&rig).members[1].weight, 3.0);
    steps(&rig, 3, Text::TargetGroupWeight);
    history.push(rig.editor.session.scene().clone());

    press(&mut rig, Text::TargetGroupObject);
    for taken in [&objects[0].name, &objects[1].name] {
        assert!(
            crate::scene_editor::component_target_group::test_item(&rig.ctx, taken).is_none(),
            "{taken} is the group's own object or already a member"
        );
    }
    let next = objects
        .get(3)
        .expect("the demo scene has a fourth object")
        .clone();
    let item = crate::scene_editor::component_target_group::test_item(&rig.ctx, &next.name)
        .expect("another object is offered");
    rig.ctx.memory_mut(|memory| memory.request_focus(item));
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert_eq!(group(&rig).members[1].object, next.id);
    assert_eq!(group(&rig).members[1].weight, 3.0);
    steps(&rig, 4, Text::TargetGroupObject);
    history.push(rig.editor.session.scene().clone());

    press(&mut rig, Text::TargetGroupRemove);
    assert_eq!(group(&rig).members.len(), 1);
    assert_eq!(group(&rig).members[0].object, objects[1].id);
    steps(&rig, 5, Text::TargetGroupRemove);

    assert!(rig.editor.save());
    let saved = std::fs::read_to_string(&rig.editor.path).unwrap();
    assert!(saved.contains("\"target_group\""), "{saved}");
    assert_eq!(
        ComponentSession::open(&rig.editor.path).unwrap().scene(),
        rig.editor.session.scene()
    );
    while let Some(expected) = history.pop() {
        rig.editor.command(Action::Undo);
        assert_eq!(rig.editor.session.scene(), &expected);
    }
}
