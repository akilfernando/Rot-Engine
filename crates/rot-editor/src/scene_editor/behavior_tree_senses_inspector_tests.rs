//! The fields of a Behavior Tree's sense nodes in the Inspector: each
//! change one Undo step that saves and reopens, and defaults write nothing.
use super::Rig;
use crate::scene_editor::component_field;
use crate::scene_editor::component_workspace::component_audio::blocking_tick;
use crate::strings::Text;
use crate::workspace::Action;
use eframe::egui;
use rot_scene::behavior_tree::{BehaviorTree, BtNode};
use rot_scene::component_scene::{Component, ComponentInstance, ComponentSession};
use serde_json::json;

const WALLS: u8 = 4;

/// A guard whose tree is `value`, with a layer named Walls.
fn rig(value: serde_json::Value) -> Rig {
    let tree: BehaviorTree = serde_json::from_value(value).unwrap();
    let mut rig = Rig::new(|scene| {
        for (id, kind) in [
            ("guard-nav", Component::NavAgent(Default::default())),
            ("guard-tree", Component::BehaviorTree(tree)),
        ] {
            scene.objects[0].components.push(ComponentInstance {
                id: id.into(),
                enabled: true,
                kind,
            });
        }
    });
    let observed = rig.editor.observed_physics().unwrap();
    let before = rig.editor.physics_settings.clone();
    let mut after = before.clone();
    after.set_layer_name(WALLS, Some("Walls".into())).unwrap();
    rig.editor
        .publish_physics_edit(&observed, &before, after, Text::PhysicsLayers)
        .unwrap();
    rig.frame(vec![]);
    rig.frame(vec![]);
    rig
}

/// Steps made since the layer was named, which is a step of its own.
fn edits(rig: &Rig) -> usize {
    rig.editor.session.history_position().0 - 1
}

fn root(rig: &Rig) -> BtNode {
    rig.editor.session.scene().objects[0]
        .components
        .iter()
        .find_map(|part| match &part.kind {
            Component::BehaviorTree(tree) => Some(tree.root.clone()),
            _ => None,
        })
        .unwrap()
}

fn activate(rig: &mut Rig, id: egui::Id) {
    rig.ctx.memory_mut(|memory| memory.request_focus(id));
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
}

/// Save, reopen, then take every step back one Undo at a time.
fn saves_and_undoes(rig: &mut Rig, steps: &[BtNode]) {
    assert!(rig.editor.save());
    assert_eq!(
        ComponentSession::open(&rig.editor.path).unwrap().scene(),
        rig.editor.session.scene()
    );
    for expected in steps.iter().rev() {
        rig.editor.command(Action::Undo);
        assert_eq!(&root(rig), expected);
    }
    assert_eq!(edits(rig), 0);
}

#[test]
fn can_see_fields_are_each_one_undo_step() {
    let mut rig = rig(json!({"root": {"type": "can_see", "tag": "visitor", "distance": 8.0}}));
    let mut steps = Vec::new();
    for (field, value) in [
        (Text::BtAngle, "90"),
        (Text::BtEyeHeight, "1.2"),
        (Text::BtTargetHeight, "-0.25"),
    ] {
        steps.push(root(&rig));
        rig.type_in(field, value);
        rig.key(egui::Key::Enter);
        rig.frame(vec![]);
        assert_eq!(edits(&rig), steps.len());
    }
    steps.push(root(&rig));
    let id = blocking_tick(&rig.ctx, WALLS).expect("the Walls tick was drawn");
    activate(&mut rig, id);
    assert_eq!(edits(&rig), steps.len());
    assert_eq!(
        serde_json::to_value(root(&rig)).unwrap(),
        json!({"type": "can_see", "tag": "visitor", "distance": 8.0, "angle": 90.0,
            "eye_height": 1.2, "target_height": -0.25,
            "blocking_layers": !(1_u32 << WALLS)})
    );
    saves_and_undoes(&mut rig, &steps);
    let file = std::fs::read_to_string(&rig.editor.path).unwrap();
    assert!(file.contains("\"angle\": 90"));
    assert!(rig.editor.save());
    let file = std::fs::read_to_string(&rig.editor.path).unwrap();
    for field in ["angle", "eye_height", "target_height", "blocking_layers"] {
        assert!(!file.contains(field), "defaults write nothing: {file}");
    }
}

#[test]
fn heard_noise_fields_are_each_one_undo_step() {
    let mut rig = rig(json!({
        "blackboard": [{"name": "at", "type": "vector"}],
        "root": {"type": "heard_noise", "store": "at"}
    }));
    let mut steps = Vec::new();
    for (field, value) in [(Text::BtNoiseTag, "glass"), (Text::BtMemory, "2.5")] {
        steps.push(root(&rig));
        rig.type_in(field, value);
        rig.key(egui::Key::Enter);
        rig.frame(vec![]);
        assert_eq!(edits(&rig), steps.len());
        assert_eq!(rig.editor.session.history_label(true), Some(field.plain()));
    }
    assert_eq!(
        serde_json::to_value(root(&rig)).unwrap(),
        json!({"type": "heard_noise", "tag": "glass", "memory": 2.5, "store": "at"})
    );
    // An empty tag hears any noise again.
    steps.push(root(&rig));
    rig.type_in(Text::BtNoiseTag, "");
    rig.key(egui::Key::Backspace);
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert_eq!(
        serde_json::to_value(root(&rig)).unwrap(),
        json!({"type": "heard_noise", "memory": 2.5, "store": "at"})
    );
    saves_and_undoes(&mut rig, &steps);
}

#[test]
fn find_spot_fields_are_each_one_undo_step() {
    let mut rig = rig(json!({
        "blackboard": [{"name": "at", "type": "vector"}],
        "root": {"type": "find_spot", "store": "at",
            "rules": [{"type": "hidden_from", "tag": "guard"}]}
    }));
    let mut steps = Vec::new();
    for (field, value) in [
        (Text::BtSpotRadius, "7.5"),
        (Text::BtSpotCount, "32"),
        (Text::BtSpotInterval, "0.5"),
    ] {
        steps.push(root(&rig));
        rig.type_in(field, value);
        rig.key(egui::Key::Enter);
        rig.frame(vec![]);
        assert_eq!(edits(&rig), steps.len());
        assert_eq!(rig.editor.session.history_label(true), Some(field.plain()));
    }
    // A rule that is not required shows its weight.
    let field = |rig: &Rig, label| component_field::test_field(&rig.ctx, label);
    assert!(field(&rig, Text::BtSpotWeight).is_none());
    steps.push(root(&rig));
    let id = field(&rig, Text::BtSpotRequired).expect("the Required tick was drawn");
    activate(&mut rig, id);
    steps.push(root(&rig));
    rig.type_in(Text::BtSpotWeight, "2.5");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert_eq!(edits(&rig), steps.len());
    assert_eq!(
        serde_json::to_value(root(&rig)).unwrap(),
        json!({"type": "find_spot", "store": "at", "radius": 7.5, "count": 32,
            "interval": 0.5, "rules": [{"type": "hidden_from", "tag": "guard",
                "weight": 2.5, "required": false}]})
    );
    saves_and_undoes(&mut rig, &steps);
}
