//! The World Part card in the Inspector: each change is one Undo step, the
//! unload distance stays the longer one, and the scene survives a save.
use super::Rig;
use crate::scene_editor::component_inspector::AddComponent;
use crate::strings::Text;
use eframe::egui;
use rot_scene::component_scene::{Component, ComponentSession};
use rot_scene::world_part::WorldPart;

fn part(rig: &Rig) -> WorldPart {
    match &rig.editor.session.scene().objects[0].components[0].kind {
        Component::WorldPart(part) => part.clone(),
        _ => unreachable!(),
    }
}

#[test]
fn the_unload_distance_stays_beyond_the_load_distance() {
    let mut rig = Rig::new(|scene| {
        scene.objects[0]
            .components
            .push(AddComponent::WorldPart.instance("east-part".into()));
    });
    assert_eq!(part(&rig), WorldPart::default());
    let mut set = |label: Text, value: &str, step: usize| {
        rig.type_in(label, value);
        rig.key(egui::Key::Enter);
        rig.frame(vec![]);
        assert_eq!(rig.editor.session.history_position(), (step, step));
        assert_eq!(rig.editor.session.history_label(true), Some(label.plain()));
        let part = part(&rig);
        [part.load_distance, part.unload_distance]
    };
    assert_eq!(set(Text::WorldPartLoad, "120", 1), [120.0, 150.0]);
    // Pushed past it, the gap of 30 stays.
    assert_eq!(set(Text::WorldPartLoad, "400", 2), [400.0, 430.0]);
    assert_eq!(set(Text::WorldPartUnload, "600", 3), [400.0, 600.0]);
    assert!(rig.editor.save());
    let saved = ComponentSession::open(&rig.editor.path).unwrap();
    assert_eq!(saved.scene(), rig.editor.session.scene());
}

#[test]
fn the_scene_and_object_rows_are_told_apart() {
    let mut rig = Rig::new(|scene| {
        let part = AddComponent::WorldPart.instance("east-part".into());
        scene.objects[0].components.push(part);
    });
    rig.frame(vec![]);
    // egui paints a warning over two controls with one ID.
    for shape in rig.frame(vec![]) {
        if let egui::Shape::Text(text) = &shape.shape {
            let text = text.galley.text();
            assert!(!text.contains(" use of "), "{text}");
        }
    }
}

/// A World Part draws nothing, so Frame Selected fits its box: the way to a
/// far part, and to Play From Scene View there.
#[test]
fn frame_selected_fits_the_box_of_a_world_part() {
    let mut rig = Rig::new(|scene| {
        let mut part = AddComponent::WorldPart.instance("east-part".into());
        part.kind = Component::WorldPart(WorldPart {
            center: [0.0, 3.0, 0.0],
            size: [40.0, 10.0, 40.0],
            ..WorldPart::default()
        });
        scene.objects[0].transform.translation = [200.0, 0.0, 0.0];
        scene.objects[0].components = vec![part];
    });
    rig.frame(vec![]);
    let id = rig.editor.session.scene().objects[0].id.clone();
    rig.editor.view.aspect = Some(1.0);
    rig.editor.selection = [id.clone()].into();
    let camera = rig.editor.frame_objects(None, None).unwrap();
    assert_eq!(camera.target, [200.0, 3.0, 0.0]);
    let (radius, distance) = (828.0_f32.sqrt(), camera.distance);
    assert!(
        distance > radius && distance < 4.0 * radius,
        "{distance} for {radius}"
    );
    assert_eq!(rig.editor.view.navigation.camera, Some(camera));

    // One that is off has nothing to show.
    let mut off = rig.editor.session.scene().objects[0].clone();
    off.components[0].enabled = false;
    let revision = rig.editor.session.revision();
    rig.editor.session.put_object(revision, off).unwrap();
    rig.editor.refresh();
    assert!(rig.editor.frame_objects(Some(&id), None).is_err());
}
