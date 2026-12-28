//! The Path card in the Inspector: Smooth and Closed are each one Undo
//! step that survives save and reopen, and the card counts the points.
use super::Rig;
use crate::scene_editor::component_field;
use crate::scene_editor::component_inspector::AddComponent;
use crate::strings::Text;
use crate::workspace::Action;
use eframe::egui;
use rot_scene::component_scene::{Component, ComponentSession};
use rot_scene::path::Path;

/// The first object has a Path; the next two are its points.
fn path_rig() -> Rig {
    Rig::new(|scene| {
        let owner = scene.objects[0].id.clone();
        scene.objects[0].parent = None;
        scene.objects[0]
            .components
            .push(AddComponent::Path.instance("rail".into()));
        for point in &mut scene.objects[1..3] {
            point.parent = Some(owner.clone());
            point.enabled = true;
        }
    })
}

fn path(rig: &Rig) -> Path {
    match &rig.editor.session.scene().objects[0].components[0].kind {
        Component::Path(path) => *path,
        _ => unreachable!(),
    }
}

fn shows(shapes: &[egui::epaint::ClippedShape], text: &str) -> bool {
    shapes.iter().any(|shape| match &shape.shape {
        egui::Shape::Text(drawn) => drawn.galley.text() == text,
        _ => false,
    })
}

#[test]
fn smooth_and_closed_are_one_undo_step_each_and_survive_reopening() {
    let mut rig = path_rig();
    assert_eq!(path(&rig), Path::default());
    let shapes = rig.frame(vec![]);
    assert!(shows(&shapes, "2 points"), "the card counts the points");
    assert!(!shows(&shapes, Text::PathTooShort.plain()));
    let mut scenes = Vec::new();
    for (count, label) in [Text::PathSmooth, Text::PathClosed].into_iter().enumerate() {
        scenes.push(rig.editor.session.scene().clone());
        let id = component_field::test_field(&rig.ctx, label).expect("the box is drawn");
        rig.ctx.memory_mut(|memory| memory.request_focus(id));
        rig.frame(vec![]);
        rig.key(egui::Key::Space);
        rig.frame(vec![]);
        assert_eq!(
            rig.editor.session.history_position(),
            (count + 1, count + 1)
        );
        assert_eq!(rig.editor.session.history_label(true), Some(label.plain()));
    }
    assert_eq!(
        path(&rig),
        Path {
            smooth: false,
            closed: true
        }
    );
    assert!(rig.editor.save());
    let saved = std::fs::read_to_string(&rig.editor.path).unwrap();
    assert!(saved.contains("\"path\""), "{saved}");
    assert_eq!(
        ComponentSession::open(&rig.editor.path).unwrap().scene(),
        rig.editor.session.scene()
    );
    for expected in scenes.iter().rev() {
        rig.editor.command(Action::Undo);
        assert_eq!(rig.editor.session.scene(), expected);
    }
}
