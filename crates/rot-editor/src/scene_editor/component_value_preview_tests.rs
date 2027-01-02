//! A component number dragged in the Inspector shows in the Scene view and
//! the Camera Preview before release, and the document waits for release.
use super::component_inspector::AddComponent;
use super::component_inspector_commit_tests::Rig;
use super::*;
use rot_scene::component_scene::{CameraView, ComponentInstance, ComponentScene};

const SELECTED: [&str; 3] = ["left", "center", "right"];

/// The workspace with its Scene view. Every object of `SELECTED` holds what
/// `build` gives for its index, and the first `count` are selected.
fn rig(count: usize, build: impl Fn(usize) -> Vec<ComponentInstance>) -> Rig {
    let mut rig = Rig::with_view(
        tempfile::tempdir().unwrap(),
        egui::vec2(1920.0, 1080.0),
        |scene: &mut ComponentScene| {
            for (index, id) in SELECTED.iter().enumerate() {
                let object = (scene.objects.iter_mut())
                    .find(|object| object.id == *id)
                    .unwrap_or_else(|| panic!("demo object {id}"));
                object.components = build(index);
            }
        },
        |editor, ui| {
            let wire = crate::editor_theme::colors(ui).success;
            ui.data_mut(|data| data.insert_temp(wire_color(), wire));
            editor.show_workspace(ui, true);
        },
    );
    select(&mut rig, &SELECTED[..count]);
    rig
}

fn select(rig: &mut Rig, ids: &[&str]) {
    rig.editor.selection = ids.iter().map(|id| id.to_string()).collect();
    rig.editor.rebuild_draft();
    rig.frame(vec![]);
    rig.frame(vec![]);
}

fn light(index: usize) -> Vec<ComponentInstance> {
    let mut light = AddComponent::Light.instance(format!("light-{index}"));
    if let Component::Light { intensity, .. } = &mut light.kind {
        *intensity = 1.0 + index as f32;
    }
    vec![light]
}

fn box_collider(index: usize) -> Vec<ComponentInstance> {
    vec![AddComponent::Collider.instance(format!("collider-{index}"))]
}

fn camera(index: usize) -> Vec<ComponentInstance> {
    let mut camera = AddComponent::Camera.instance(format!("camera-{index}"));
    if let Component::Camera { view, .. } = &mut camera.kind {
        *view = CameraView::transform_perspective(40.0);
    }
    vec![camera]
}

fn drawn_intensity(rig: &Rig, index: usize) -> f32 {
    let preview = rig.editor.active_preview().expect("a drawn scene");
    let light = preview.scene().lighting.light(&format!("light-{index}"));
    light.expect("the light is drawn").intensity
}

fn saved_intensity(rig: &Rig, index: usize) -> f32 {
    let scene = rig.editor.session.scene();
    let object = (scene.objects.iter())
        .find(|object| object.id == SELECTED[index])
        .unwrap();
    match &object.components[0].kind {
        Component::Light { intensity, .. } => *intensity,
        _ => panic!("light"),
    }
}

fn wire_color() -> egui::Id {
    egui::Id::unique("collider-wire-color")
}

/// The collider wires painted in `shapes`.
fn wires(rig: &Rig, shapes: &[egui::epaint::ClippedShape]) -> Vec<[egui::Pos2; 2]> {
    let wire = rig
        .ctx
        .data(|data| data.get_temp::<egui::Color32>(wire_color()));
    shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::LineSegment { points, stroke } if Some(stroke.color) == wire => {
                Some(*points)
            }
            _ => None,
        })
        .collect()
}

fn button(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

/// The middle of the field last drawn for `label`.
fn field(rig: &Rig, label: Text) -> egui::Pos2 {
    let id = component_field::test_field(&rig.ctx, label)
        .unwrap_or_else(|| panic!("Missing {}", label.plain()));
    rig.ctx
        .read_response(id)
        .expect("drawn field")
        .rect
        .center()
}

/// The middle of `label`'s text in the Inspector.
fn caption(rig: &mut Rig, label: Text) -> egui::Pos2 {
    let shapes = rig.frame(vec![]);
    shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.job.text == label.plain() => {
                Some(egui::Rect::from_min_size(text.pos, text.galley.size()).center())
            }
            _ => None,
        })
        .find(|point| point.x > 960.0)
        .unwrap_or_else(|| panic!("Missing {} in the Inspector", label.plain()))
}

fn press(rig: &mut Rig, at: egui::Pos2) {
    rig.frame(vec![egui::Event::PointerMoved(at)]);
    rig.frame(vec![button(at, true)]);
}

/// Move the held pointer to `at`. A first movement only starts the drag, and
/// the view is drawn before the Inspector, so each takes one more frame.
fn drag_to(rig: &mut Rig, at: egui::Pos2) -> Vec<egui::epaint::ClippedShape> {
    rig.frame(vec![egui::Event::PointerMoved(at)]);
    rig.frame(vec![]);
    rig.frame(vec![])
}

fn release(rig: &mut Rig, at: egui::Pos2) {
    rig.frame(vec![button(at, false)]);
    rig.frame(vec![]);
}

/// The document, its revision, the unsaved mark and Undo are as at the start.
fn assert_untouched(rig: &Rig, before: &ComponentScene) {
    let session = &rig.editor.session;
    assert_eq!(session.scene(), before);
    assert_eq!(session.revision(), 0);
    assert_eq!(session.history_position(), (0, 0));
    assert!(!session.is_dirty());
}

fn right(at: egui::Pos2, by: f32) -> egui::Pos2 {
    at + egui::vec2(by, 0.0)
}

#[test]
fn a_dragged_light_intensity_shows_live_and_is_one_undo_step() {
    let mut rig = rig(1, light);
    let before = rig.editor.session.scene().clone();
    let at = field(&rig, Text::Intensity);
    press(&mut rig, at);
    let mut last = drawn_intensity(&rig, 0);
    for step in 1..=30 {
        drag_to(&mut rig, right(at, 10.0 * step as f32));
        let drawn = drawn_intensity(&rig, 0);
        assert!(drawn > last, "movement {step}: {drawn} after {last}");
        last = drawn;
        assert_untouched(&rig, &before);
    }
    release(&mut rig, right(at, 300.0));
    assert_eq!(rig.editor.session.revision(), 1);
    assert_eq!(rig.editor.session.history_position(), (1, 1));
    assert_eq!(saved_intensity(&rig, 0), last);
    assert_eq!(drawn_intensity(&rig, 0), last);
    let label = rig.editor.session.history_label(true);
    assert_eq!(label, Some(Text::Intensity.plain()));
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &before);
    assert_eq!(drawn_intensity(&rig, 0), 1.0);
}

#[test]
fn a_light_intensity_dragged_on_three_objects_shows_live() {
    let mut rig = rig(3, light);
    let before = rig.editor.session.scene().clone();
    let at = caption(&mut rig, Text::Intensity);
    press(&mut rig, at);
    for step in 1..=30 {
        drag_to(&mut rig, right(at, 2.0 * step as f32));
        assert_untouched(&rig, &before);
    }
    // Different values move together by what was dragged.
    let moved = drawn_intensity(&rig, 0) - 1.0;
    assert!(moved > 0.1, "{moved}");
    for index in 1..3 {
        let by = drawn_intensity(&rig, index) - (1.0 + index as f32);
        assert!((by - moved).abs() < 1e-3, "{by} beside {moved}");
    }
    release(&mut rig, right(at, 60.0));
    assert_eq!(rig.editor.session.history_position(), (1, 1));
    assert!((saved_intensity(&rig, 2) - 3.0 - moved).abs() < 1e-3);
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &before);
}

#[test]
fn a_dragged_box_size_moves_its_wire_for_one_and_for_three_objects() {
    for count in [1, 3] {
        let mut rig = rig(count, box_collider);
        let before = rig.editor.session.scene().clone();
        let shapes = rig.frame(vec![]);
        let at_rest = wires(&rig, &shapes);
        assert_eq!(at_rest.len(), 12 * count, "a box has twelve edges");
        // One object's field is dragged, and the axis letter of several.
        let at = if count == 1 {
            field(&rig, Text::ComponentSize)
        } else {
            let row = caption(&mut rig, Text::ComponentSize);
            let letter = shapes.iter().filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.job.text == "Z" => {
                    Some(egui::Rect::from_min_size(text.pos, text.galley.size()).center())
                }
                _ => None,
            });
            letter
                .filter(|point| point.x > 960.0 && point.y > row.y - 10.0)
                .min_by(|a, b| a.y.total_cmp(&b.y))
                .expect("the Z of Size")
        };
        press(&mut rig, at);
        let shapes = drag_to(&mut rig, right(at, 80.0));
        let dragged = wires(&rig, &shapes);
        assert_eq!(dragged.len(), at_rest.len());
        assert_ne!(dragged, at_rest, "{count} selected");
        assert_untouched(&rig, &before);
        let shapes = rig.key(egui::Key::Escape);
        drop(shapes);
        let shapes = rig.frame(vec![]);
        assert_eq!(wires(&rig, &shapes), at_rest, "Escape puts the wire back");
        release(&mut rig, right(at, 80.0));
        assert_untouched(&rig, &before);
    }
}

#[test]
fn a_dragged_field_of_view_shows_in_the_camera_preview() {
    let mut rig = rig(1, camera);
    let before = rig.editor.session.scene().clone();
    assert_eq!(rig.editor.camera_preview.shown_fov(), Some(40.0));
    let at = field(&rig, Text::CameraVerticalFov);
    press(&mut rig, at);
    drag_to(&mut rig, right(at, 60.0));
    let shown = rig.editor.camera_preview.shown_fov().unwrap();
    assert!(shown > 41.0, "{shown}");
    assert_untouched(&rig, &before);
    release(&mut rig, right(at, 60.0));
    assert_eq!(rig.editor.session.history_position(), (1, 1));
    assert_eq!(rig.editor.camera_preview.shown_fov(), Some(shown));
}

#[test]
fn escape_puts_a_dragged_intensity_back_for_one_and_for_three_objects() {
    for count in [1, 3] {
        let mut rig = rig(count, light);
        let before = rig.editor.session.scene().clone();
        let at = if count == 1 {
            field(&rig, Text::Intensity)
        } else {
            caption(&mut rig, Text::Intensity)
        };
        press(&mut rig, at);
        drag_to(&mut rig, right(at, 50.0));
        assert!(drawn_intensity(&rig, 0) > 1.1, "{count} selected");
        rig.key(egui::Key::Escape);
        rig.frame(vec![]);
        assert_eq!(drawn_intensity(&rig, 0), 1.0);
        // The button is still down: the rest of the movement does nothing.
        drag_to(&mut rig, right(at, 90.0));
        assert_eq!(drawn_intensity(&rig, 0), 1.0);
        release(&mut rig, right(at, 90.0));
        assert_untouched(&rig, &before);
    }
}

fn projections() -> usize {
    super::open_scenes::PROJECTIONS.with(std::cell::Cell::get)
}

#[test]
fn typing_and_an_untouched_inspector_project_no_more_than_before() {
    let mut rig = rig(1, light);
    let start = projections();
    for _ in 0..5 {
        rig.frame(vec![]);
    }
    assert_eq!(projections(), start, "nothing is touched");
    rig.type_in(Text::Intensity, "2.5");
    rig.frame(vec![]);
    assert_eq!(projections(), start, "typing stays in the field");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert_eq!(saved_intensity(&rig, 0), 2.5);
    assert_eq!(projections(), start + 1, "Enter commits once");

    // Two movements, a pause and a release: two pictures and the commit.
    let at = field(&rig, Text::Intensity);
    press(&mut rig, at);
    assert_eq!(projections(), start + 1, "a press is no movement");
    drag_to(&mut rig, right(at, 20.0));
    drag_to(&mut rig, right(at, 40.0));
    for _ in 0..5 {
        rig.frame(vec![]);
    }
    assert_eq!(projections(), start + 3);
    release(&mut rig, right(at, 40.0));
    assert_eq!(projections(), start + 4);
}

#[test]
fn a_drag_ends_when_the_selection_or_the_scene_changes_or_focus_goes() {
    type Change = fn(&mut Rig);
    let changes: [(&str, Change); 3] = [
        ("selection", |rig| {
            rig.editor.select(Some(SELECTED[1].into()))
        }),
        ("scene", |rig| {
            let mut object = rig.editor.session.scene().objects[2].clone();
            object.name = "Renamed".into();
            let revision = rig.editor.session.revision();
            rig.editor.session.put_object(revision, object).unwrap();
            rig.editor.refresh();
        }),
        ("focus", |rig| rig.focused = false),
    ];
    for count in [1, 3] {
        for (name, change) in changes {
            let mut rig = rig(count, light);
            let at = if count == 1 {
                field(&rig, Text::Intensity)
            } else {
                caption(&mut rig, Text::Intensity)
            };
            press(&mut rig, at);
            drag_to(&mut rig, right(at, 50.0));
            assert!(drawn_intensity(&rig, 0) > 1.1, "{name}, {count} selected");
            assert!(rig.editor.authored_edit_pending());
            change(&mut rig);
            rig.frame(vec![]);
            rig.focused = true;
            drag_to(&mut rig, right(at, 90.0));
            release(&mut rig, right(at, 90.0));
            assert!(!rig.editor.authored_edit_pending());
            for index in 0..3 {
                let value = 1.0 + index as f32;
                assert_eq!(drawn_intensity(&rig, index), value, "{name}");
                assert_eq!(saved_intensity(&rig, index), value, "{name}");
            }
        }
    }
}

#[test]
fn an_ai_app_waits_for_a_drag_and_its_request_changes_nothing() {
    let mut rig = rig(1, light);
    let before = rig.editor.session.scene().clone();
    let at = field(&rig, Text::Intensity);
    press(&mut rig, at);
    drag_to(&mut rig, right(at, 50.0));
    let reply = rig.editor.ai_command(
        "scene",
        "scene_rename",
        &serde_json::json!({
            "expected_session_token": "scene",
            "expected_revision": "0",
            "object_id": SELECTED[1],
            "name": "AI rename",
        }),
    );
    assert_eq!(reply["error"]["code"], "drafts_pending", "{reply}");
    assert_untouched(&rig, &before);
    release(&mut rig, right(at, 50.0));
    assert_eq!(rig.editor.session.history_position(), (1, 1));
}

#[test]
fn a_value_the_scene_refuses_leaves_the_last_good_picture() {
    let mut rig = rig(1, |index| {
        vec![AddComponent::SpotLight.instance(format!("light-{index}"))]
    });
    let before = rig.editor.session.scene().clone();
    let cone = |rig: &Rig| {
        let preview = rig.editor.active_preview().unwrap();
        match preview.scene().lighting.light("light-0").unwrap().kind {
            rot_scene::LightKind::Spot {
                inner_degrees,
                outer_degrees,
                ..
            } => (inner_degrees, outer_degrees),
            _ => panic!("spot"),
        }
    };
    let (inner, outer) = cone(&rig);
    assert!(inner < outer);
    let at = field(&rig, Text::SpotInnerAngle);
    press(&mut rig, at);
    drag_to(&mut rig, right(at, (outer - inner) * 2.0));
    let good = cone(&rig);
    assert!(good.0 > inner && good.0 < outer);
    // An inner angle past the outer one.
    drag_to(&mut rig, right(at, (outer - inner) * 4.0 + 80.0));
    assert_eq!(cone(&rig), good);
    release(&mut rig, right(at, (outer - inner) * 4.0 + 80.0));
    assert_untouched(&rig, &before);
    assert_eq!(cone(&rig), (inner, outer));
}

#[test]
fn a_scene_too_slow_to_follow_a_drag_changes_on_release() {
    let mut rig = rig(1, light);
    rig.editor.value_budget = std::time::Duration::ZERO;
    let at = field(&rig, Text::Intensity);
    press(&mut rig, at);
    for step in 1..=4 {
        drag_to(&mut rig, right(at, 20.0 * step as f32));
    }
    assert_eq!(drawn_intensity(&rig, 0), 1.0);
    release(&mut rig, right(at, 80.0));
    assert!(saved_intensity(&rig, 0) > 1.1);
    assert_eq!(drawn_intensity(&rig, 0), saved_intensity(&rig, 0));
}

/// Fields that adjust others do so in the picture only, and from the saved
/// values on each movement.
#[test]
fn a_dragged_capsule_radius_leaves_the_height_it_passed() {
    let mut rig = rig(1, |index| {
        let mut collider = AddComponent::Collider.instance(format!("collider-{index}"));
        if let Component::Collider { shape, .. } = &mut collider.kind {
            *shape = rot_scene::ColliderShape::Capsule {
                radius: 0.5,
                height: 1.5,
            };
        }
        vec![collider]
    });
    let before = rig.editor.session.scene().clone();
    let capsule = |scene: &ComponentScene| {
        let object = (scene.objects.iter())
            .find(|object| object.id == SELECTED[0])
            .unwrap();
        match object.components[0].kind {
            Component::Collider {
                shape: rot_scene::ColliderShape::Capsule { radius, height },
                ..
            } => (radius, height),
            _ => panic!("capsule"),
        }
    };
    let at = field(&rig, Text::ComponentRadius);
    press(&mut rig, at);
    drag_to(&mut rig, right(at, 100.0));
    let (radius, height) = capsule(rig.editor.shown_scene());
    assert!(radius > 1.0 && height == 2.0 * radius, "{radius}, {height}");
    assert_untouched(&rig, &before);
    drag_to(&mut rig, right(at, 20.0));
    let (radius, height) = capsule(rig.editor.shown_scene());
    assert!(radius > 0.5 && height == 1.5, "{radius}, {height}");
    release(&mut rig, right(at, 20.0));
    assert_eq!(rig.editor.session.history_position(), (1, 1));
    assert_eq!(capsule(rig.editor.session.scene()), (radius, height));
}

#[test]
fn shared_audio_and_canvas_numbers_drag_by_their_label_and_show_live() {
    let mut rig = rig(3, |index| {
        vec![AddComponent::AudioSource.instance(format!("audio-{index}"))]
    });
    let before = rig.editor.session.scene().clone();
    let ranges = |rig: &Rig| -> Vec<f32> {
        (rig.editor.shown_markers().audio_ranges().iter())
            .map(|(_, [least, _])| *least)
            .collect()
    };
    let start = ranges(&rig);
    assert_eq!(start.len(), 3);
    let at = caption(&mut rig, Text::AudioMinDistance);
    press(&mut rig, at);
    drag_to(&mut rig, right(at, 20.0));
    let moved = ranges(&rig);
    assert!(moved.iter().zip(&start).all(|(new, old)| new > old));
    assert_untouched(&rig, &before);
    release(&mut rig, right(at, 20.0));
    assert_eq!(ranges(&rig), moved);
    assert_eq!(rig.editor.session.history_position(), (1, 1));

    let mut rig = self::rig(3, |index| {
        vec![AddComponent::UiCanvas.instance(format!("canvas-{index}"))]
    });
    let before = rig.editor.session.scene().clone();
    let orders = |scene: &ComponentScene| -> Vec<i32> {
        (scene.objects.iter())
            .flat_map(|object| &object.components)
            .filter_map(|component| match &component.kind {
                Component::UiCanvas(canvas) => Some(canvas.sort_order),
                _ => None,
            })
            .collect()
    };
    let at = field(&rig, Text::UiSortOrder);
    press(&mut rig, at);
    drag_to(&mut rig, right(at, 20.0));
    let moved = orders(rig.editor.shown_scene());
    assert!(moved[0] > 5 && moved == [moved[0]; 3], "{moved:?}");
    assert_untouched(&rig, &before);
    release(&mut rig, right(at, 20.0));
    assert_eq!(orders(rig.editor.session.scene()), moved);
    assert_eq!(rig.editor.session.history_position(), (1, 1));
}

/// As for a dragged Transform number, Play waits for the pointer.
#[test]
fn play_does_not_start_over_an_unfinished_value() {
    let mut rig = rig(1, light);
    let at = field(&rig, Text::Intensity);
    press(&mut rig, at);
    drag_to(&mut rig, right(at, 50.0));
    rig.editor.command(Action::Play);
    drag_to(&mut rig, right(at, 60.0));
    assert!(!rig.editor.runtime.in_play_mode());
    let drawn = drawn_intensity(&rig, 0);
    assert!(drawn > 1.1);
    release(&mut rig, right(at, 60.0));
    assert_eq!(saved_intensity(&rig, 0), drawn);
    assert_eq!(rig.editor.session.history_position(), (1, 1));
}

#[test]
fn a_dragged_decal_size_moves_its_box() {
    let mut rig = rig(1, |index| {
        vec![AddComponent::Decal.instance(format!("decal-{index}"))]
    });
    let before = rig.editor.session.scene().clone();
    // The box and its arrow are the only lines this wide.
    let drawn = |shapes: &[egui::epaint::ClippedShape]| -> Vec<[egui::Pos2; 2]> {
        (shapes.iter())
            .filter_map(|shape| match &shape.shape {
                egui::Shape::LineSegment { points, stroke } if stroke.width == 1.75 => {
                    Some(*points)
                }
                _ => None,
            })
            .collect()
    };
    let start = drawn(&rig.frame(vec![]));
    assert!(!start.is_empty());
    let at = field(&rig, Text::DecalSizeY);
    press(&mut rig, at);
    let moved = drawn(&drag_to(&mut rig, right(at, 60.0)));
    assert_ne!(moved, start);
    assert_untouched(&rig, &before);
    release(&mut rig, right(at, 60.0));
    assert_eq!(drawn(&rig.frame(vec![])), moved);
    assert_eq!(rig.editor.session.history_position(), (1, 1));
}

/// The axis letters of the vector row `label`, from left to right.
fn axes(rig: &mut Rig, label: Text) -> [egui::Pos2; 3] {
    let row = caption(rig, label);
    let shapes = rig.frame(vec![]);
    ["X", "Y", "Z"].map(|letter| {
        (shapes.iter())
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.job.text == letter => {
                    Some(egui::Rect::from_min_size(text.pos, text.galley.size()).center())
                }
                _ => None,
            })
            .filter(|point| point.x > 960.0 && point.y > row.y - 10.0)
            .min_by(|a, b| a.y.total_cmp(&b.y))
            .unwrap_or_else(|| panic!("the {letter} of {}", label.plain()))
    })
}

/// Click the number field at `at` and type over its text.
fn type_at(rig: &mut Rig, at: egui::Pos2, value: &str) {
    press(rig, at);
    release(rig, at);
    let modifiers = egui::Modifiers::COMMAND;
    rig.frame(vec![
        egui::Event::ModifiersChanged(modifiers),
        egui::Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        },
        egui::Event::ModifiersChanged(egui::Modifiers::NONE),
        egui::Event::Text(value.into()),
    ]);
}

fn saved_box_size(rig: &Rig) -> [f32; 3] {
    let scene = rig.editor.session.scene();
    let object = (scene.objects.iter())
        .find(|object| object.id == SELECTED[0])
        .unwrap();
    match &object.components[0].kind {
        Component::Collider {
            shape: rot_scene::ColliderShape::Box { half_extents },
            ..
        } => half_extents.map(|half| 2.0 * half),
        other => panic!("box: {other:?}"),
    }
}

/// An axis letter is dragged from the press on, in the frame that also takes
/// the text of the field left behind.
#[test]
fn a_typed_number_is_kept_when_an_axis_letter_is_pressed_next() {
    // The letter beside the typed field, its own letter, and a move that
    // comes in the same frame as the press.
    for (letter, moved_at_once) in [(1, false), (0, false), (1, true)] {
        let case = format!("letter {letter}, moved at once: {moved_at_once}");
        let mut rig = rig(1, box_collider);
        let start = saved_box_size(&rig);
        let letters = axes(&mut rig, Text::ComponentSize);
        type_at(&mut rig, letters[0].lerp(letters[1], 0.5), "3");
        assert_eq!(saved_box_size(&rig), start, "{case}: still typing");
        let at = letters[letter];
        if moved_at_once {
            rig.frame(vec![
                egui::Event::PointerMoved(at),
                button(at, true),
                egui::Event::PointerMoved(right(at, 2.0)),
            ]);
        } else {
            press(&mut rig, at);
        }
        assert_eq!(saved_box_size(&rig)[0], 3.0, "{case}: saved by the press");
        assert_eq!(rig.editor.session.history_position(), (1, 1), "{case}");
        drag_to(&mut rig, right(at, 60.0));
        assert!(rig.editor.value_preview.is_some(), "{case}: still dragging");
        assert_eq!(rig.editor.session.history_position(), (1, 1), "{case}");
        release(&mut rig, right(at, 60.0));
        let size = saved_box_size(&rig);
        if letter == 0 {
            assert!(size[0] > 3.1, "{case}: {size:?}");
        } else {
            assert_eq!(size[0], 3.0, "{case}");
            assert!(size[letter] > start[letter] + 0.1, "{case}: {size:?}");
        }
        assert_eq!(rig.editor.session.history_position(), (2, 2), "{case}");
        rig.editor.command(Action::Undo);
        rig.editor.command(Action::Undo);
        assert_eq!(saved_box_size(&rig), start, "{case}");
    }
}

/// A Transform value typed first is saved, and does not end the new drag.
#[test]
fn a_typed_position_does_not_end_the_drag_of_an_axis_letter() {
    let mut rig = rig(1, box_collider);
    let start = saved_box_size(&rig);
    let position = axes(&mut rig, Text::ComponentPosition);
    let letters = axes(&mut rig, Text::ComponentSize);
    type_at(&mut rig, position[0].lerp(position[1], 0.5), "7");
    press(&mut rig, letters[1]);
    drag_to(&mut rig, right(letters[1], 60.0));
    assert!(rig.editor.value_preview.is_some(), "still dragging");
    release(&mut rig, right(letters[1], 60.0));
    assert!(saved_box_size(&rig)[1] > start[1] + 0.1);
    let scene = rig.editor.session.scene();
    let object = (scene.objects.iter())
        .find(|object| object.id == SELECTED[0])
        .unwrap();
    assert_eq!(object.transform.translation[0], 7.0);
    assert_eq!(rig.editor.session.history_position(), (2, 2));
}

/// The frame that starts a drag does not show its value, so it asks for the
/// next one: a pointer that then rests sends no event.
#[test]
fn a_first_movement_shows_without_a_second() {
    let mut rig = rig(1, light);
    let at = field(&rig, Text::Intensity);
    press(&mut rig, at);
    let moved = egui::Event::PointerMoved(right(at, 50.0));
    let output = rig.frame_output(vec![moved]);
    let wait = output.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
    assert!(wait.is_zero(), "{wait:?}");
    rig.frame(vec![]);
    assert!(drawn_intensity(&rig, 0) > 1.1);
}

#[test]
fn a_dragged_navigation_link_moves_its_arc() {
    let mut rig = rig(1, |index| {
        vec![AddComponent::NavLink.instance(format!("link-{index}"))]
    });
    let before = rig.editor.session.scene().clone();
    let arc = |shapes: &[egui::epaint::ClippedShape]| -> Vec<[egui::Pos2; 2]> {
        (shapes.iter())
            .filter_map(|shape| match &shape.shape {
                egui::Shape::LineSegment { points, stroke } if stroke.width == 2.0 => Some(*points),
                _ => None,
            })
            .collect()
    };
    let start = arc(&rig.frame(vec![]));
    assert!(start.len() >= 24, "{}", start.len());
    let at = field(&rig, Text::NavLinkArc);
    press(&mut rig, at);
    let moved = arc(&drag_to(&mut rig, right(at, 60.0)));
    assert_ne!(moved, start);
    assert_untouched(&rig, &before);
    release(&mut rig, right(at, 60.0));
    assert_eq!(arc(&rig.frame(vec![])), moved);
}

#[test]
fn walkable_ground_stays_while_a_number_is_dragged() {
    let mut rig = rig(1, light);
    rig.editor.physics_debug.show_walkable_for_test();
    rig.frame(vec![]);
    assert!(rig.editor.physics_debug.walkable_shown_for_test());
    let at = field(&rig, Text::Intensity);
    press(&mut rig, at);
    drag_to(&mut rig, right(at, 50.0));
    assert!(rig.editor.value_preview.is_some());
    assert!(rig.editor.physics_debug.walkable_shown_for_test());
    release(&mut rig, right(at, 50.0));
    assert!(rig.editor.physics_debug.walkable_shown_for_test());
}

#[test]
#[ignore = "timing; run with --ignored --nocapture"]
fn bench_one_movement_in_a_scene_of_5000_objects() {
    let mut rig = Rig::with_view(
        tempfile::tempdir().unwrap(),
        egui::vec2(1920.0, 1080.0),
        |scene| {
            *scene = rot_render::benchmark::scene(5_000).unwrap();
            scene.objects[0].components.extend(light(0));
        },
        |editor, ui| {
            editor.show_workspace(ui, true);
        },
    );
    rig.editor.value_budget = std::time::Duration::MAX;
    let id = rig.editor.session.scene().objects[0].id.clone();
    select(&mut rig, &[&id]);
    let at = field(&rig, Text::Intensity);
    let quantiles = |mut times: Vec<f64>| {
        times.sort_by(f64::total_cmp);
        (times[times.len() / 2], times[times.len() * 95 / 100])
    };
    let frame = |rig: &mut Rig, events| {
        let start = std::time::Instant::now();
        rig.frame(events);
        start.elapsed().as_secs_f64() * 1e3
    };
    let idle = (0..40).map(|_| frame(&mut rig, vec![])).collect();
    press(&mut rig, at);
    // The first movement is long enough to start the drag.
    drag_to(&mut rig, right(at, 10.0));
    let start = projections();
    let moved = (1..=40)
        .map(|step| {
            let to = right(at, 10.0 + 5.0 * step as f32);
            frame(&mut rig, vec![egui::Event::PointerMoved(to)])
        })
        .collect();
    assert_eq!(projections(), start + 40);
    let (idle, moved) = (quantiles(idle), quantiles(moved));
    println!(
        "5000 objects: idle frame p50 {:.2} ms, p95 {:.2} ms; frame with one movement p50 {:.2} ms, p95 {:.2} ms; the preview may take {:?}",
        idle.0, idle.1, moved.0, moved.1, component_value_preview::MOVEMENT_BUDGET,
    );
}
