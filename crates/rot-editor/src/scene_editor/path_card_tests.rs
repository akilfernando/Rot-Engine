//! The Path card in the Inspector: Smooth and Closed are each one Undo
//! step that survives save and reopen, and the card counts the points. The
//! Path Mesh card beside it says what is missing.
use super::Rig;
use crate::scene_editor::component_field;
use crate::scene_editor::component_inspector::AddComponent;
use crate::strings::Text;
use crate::workspace::Action;
use eframe::egui;
use rot_scene::component_scene::{Component, ComponentSession};
use rot_scene::path::Path;
use rot_scene::path_mesh::PathMesh;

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

fn mesh(rig: &Rig) -> PathMesh {
    rig.editor.session.scene().objects[0]
        .components
        .iter()
        .find_map(|part| match &part.kind {
            Component::PathMesh(mesh) => Some(*mesh),
            _ => None,
        })
        .expect("a Path Mesh")
}

#[test]
fn a_path_mesh_card_edits_each_setting_and_says_what_is_missing() {
    let mut rig = Rig::new(|scene| {
        let owner = scene.objects[0].id.clone();
        scene.objects[0].parent = None;
        scene.objects[0].components = vec![AddComponent::PathMesh.instance("road-mesh".into())];
        for (index, point) in scene.objects[1..3].iter_mut().enumerate() {
            point.parent = Some(owner.clone());
            point.enabled = true;
            point.transform.translation = [0.0, 0.0, 10.0 * index as f32];
        }
    });
    let shapes = rig.frame(vec![]);
    for label in [
        "Width",
        "Thickness",
        "Texture Length",
        "Follow Ground",
        "Height Offset",
    ] {
        assert!(shows(&shapes, label), "{label}");
    }
    assert!(shows(&shapes, Text::PathMeshNeedsPath.plain()));
    assert!(shows(&shapes, Text::PathMeshNeedsRenderer.plain()));

    // With both beside it nothing is missing, and the object has a mesh.
    let mut object = rig.editor.session.scene().objects[0].clone();
    object
        .components
        .push(AddComponent::Path.instance("rail".into()));
    object
        .components
        .push(AddComponent::MeshRenderer.instance("shown".into()));
    let revision = rig.editor.session.revision();
    rig.editor.session.put_object(revision, object).unwrap();
    rig.editor.refresh();
    let shapes = rig.frame(vec![]);
    assert!(!shows(&shapes, Text::PathMeshNeedsPath.plain()));
    assert!(!shows(&shapes, Text::PathMeshNeedsRenderer.plain()));
    assert!(!shows(&shapes, Text::PathMeshNoGround.plain()));
    let preview = rig.editor.preview.as_ref().unwrap();
    assert!((preview.path_mesh(0).unwrap().length - 10.0).abs() < 1e-6);

    // Follow Ground is one Undo step, and without a terrain the card says so.
    let steps = rig.editor.session.history_position().0;
    let id = component_field::test_field(&rig.ctx, Text::PathMeshFollowGround).unwrap();
    rig.ctx.memory_mut(|memory| memory.request_focus(id));
    rig.frame(vec![]);
    rig.key(egui::Key::Space);
    rig.frame(vec![]);
    let shapes = rig.frame(vec![]);
    assert!(mesh(&rig).follow_ground);
    assert_eq!(rig.editor.session.history_position().0, steps + 1);
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::PathMeshFollowGround.plain())
    );
    assert!(shows(&shapes, Text::PathMeshNoGround.plain()));
    rig.editor.command(Action::Undo);
    assert_eq!(mesh(&rig), PathMesh::default());
}
